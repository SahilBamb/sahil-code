use claw_core::{ApiClient, ApiRequest, AssistantEvent, RuntimeError, TokenUsage};
use claw_core::session::{ContentBlock, MessageRole};
use serde_json::{json, Value};

use crate::types::ProviderConfig;

pub struct OllamaProvider {
    config: ProviderConfig,
    client: reqwest::blocking::Client,
}

impl OllamaProvider {
    pub fn new(config: ProviderConfig) -> Result<Self, RuntimeError> {
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(300))
            .build()
            .map_err(|e| RuntimeError::new(format!("failed to build HTTP client: {e}")))?;

        Ok(Self { config, client })
    }
}

impl ApiClient for OllamaProvider {
    fn stream(&mut self, request: ApiRequest) -> Result<Vec<AssistantEvent>, RuntimeError> {
        let messages = convert_messages(&request);

        let mut body = json!({
            "model": self.config.model,
            "messages": messages,
            "stream": false,
        });

        if !self.config.tool_specs.is_empty() {
            let tools: Vec<Value> = self.config.tool_specs.iter().map(|spec| {
                json!({
                    "type": "function",
                    "function": {
                        "name": spec.name,
                        "description": spec.description,
                        "parameters": spec.parameters
                    }
                })
            }).collect();
            body["tools"] = Value::Array(tools);
        }

        let url = format!("{}/api/chat", self.config.base_url.trim_end_matches('/'));

        let response = self.client
            .post(&url)
            .json(&body)
            .send()
            .map_err(|e| RuntimeError::new(format!("Ollama request failed: {e}")))?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().unwrap_or_default();
            return Err(RuntimeError::new(format!("Ollama API error {status}: {body}")));
        }

        let resp_json: Value = response.json()
            .map_err(|e| RuntimeError::new(format!("failed to parse Ollama response: {e}")))?;

        parse_response(&resp_json)
    }
}

fn convert_messages(request: &ApiRequest) -> Vec<Value> {
    let mut messages = Vec::new();

    if !request.system_prompt.is_empty() {
        messages.push(json!({
            "role": "system",
            "content": request.system_prompt.join("\n\n")
        }));
    }

    for msg in &request.messages {
        match msg.role {
            MessageRole::User => {
                for block in &msg.blocks {
                    if let ContentBlock::Text { text } = block {
                        messages.push(json!({
                            "role": "user",
                            "content": text
                        }));
                    }
                }
            }
            MessageRole::Assistant => {
                let mut text_parts = Vec::new();
                let mut tool_calls = Vec::new();

                for block in &msg.blocks {
                    match block {
                        ContentBlock::Text { text } => text_parts.push(text.clone()),
                        ContentBlock::ToolUse { id: _, name, input } => {
                            let args: Value = serde_json::from_str(input).unwrap_or(Value::String(input.clone()));
                            tool_calls.push(json!({
                                "function": {
                                    "name": name,
                                    "arguments": args
                                }
                            }));
                        }
                        _ => {}
                    }
                }

                let mut msg_obj = json!({
                    "role": "assistant",
                    "content": text_parts.join("\n")
                });

                if !tool_calls.is_empty() {
                    msg_obj["tool_calls"] = Value::Array(tool_calls);
                }

                messages.push(msg_obj);
            }
            MessageRole::Tool => {
                for block in &msg.blocks {
                    if let ContentBlock::ToolResult { output, .. } = block {
                        messages.push(json!({
                            "role": "tool",
                            "content": output
                        }));
                    }
                }
            }
            _ => {}
        }
    }

    messages
}

fn parse_response(resp: &Value) -> Result<Vec<AssistantEvent>, RuntimeError> {
    let mut events = Vec::new();

    if let Some(message) = resp.get("message") {
        if let Some(content) = message.get("content").and_then(|c| c.as_str()) {
            if !content.is_empty() {
                events.push(AssistantEvent::TextDelta(content.to_string()));
            }
        }

        if let Some(tool_calls) = message.get("tool_calls").and_then(|t| t.as_array()) {
            for (i, tc) in tool_calls.iter().enumerate() {
                if let Some(func) = tc.get("function") {
                    let name = func.get("name").and_then(|n| n.as_str()).unwrap_or("unknown");
                    let args = func.get("arguments").cloned().unwrap_or(Value::Object(Default::default()));
                    let input_str = if args.is_string() {
                        args.as_str().unwrap_or("{}").to_string()
                    } else {
                        serde_json::to_string(&args).unwrap_or_else(|_| "{}".to_string())
                    };
                    events.push(AssistantEvent::ToolUse {
                        id: format!("ollama-tool-{i}"),
                        name: name.to_string(),
                        input: input_str,
                    });
                }
            }
        }
    }

    let prompt_tokens = resp.get("prompt_eval_count").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let output_tokens = resp.get("eval_count").and_then(|v| v.as_u64()).unwrap_or(0) as u32;

    events.push(AssistantEvent::Usage(TokenUsage {
        input_tokens: prompt_tokens,
        output_tokens,
        ..Default::default()
    }));
    events.push(AssistantEvent::MessageStop);

    if events.len() <= 2 {
        return Err(RuntimeError::new("Ollama returned empty response"));
    }

    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_simple_response() {
        let resp = json!({
            "message": {
                "role": "assistant",
                "content": "Hello world"
            },
            "prompt_eval_count": 10,
            "eval_count": 5
        });
        let events = parse_response(&resp).unwrap();
        assert!(events.iter().any(|e| matches!(e, AssistantEvent::TextDelta(t) if t == "Hello world")));
        assert!(events.iter().any(|e| matches!(e, AssistantEvent::MessageStop)));
    }

    #[test]
    fn parses_tool_call_response() {
        let resp = json!({
            "message": {
                "role": "assistant",
                "content": "",
                "tool_calls": [{
                    "function": {
                        "name": "bash",
                        "arguments": {"command": "ls"}
                    }
                }]
            },
            "prompt_eval_count": 15,
            "eval_count": 8
        });
        let events = parse_response(&resp).unwrap();
        assert!(events.iter().any(|e| matches!(e, AssistantEvent::ToolUse { name, .. } if name == "bash")));
    }
}
