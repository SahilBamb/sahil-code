use std::io::{self, Write};

use claw_core::{
    ApiClient, ApiRequest, AssistantEvent, ContentBlock, ConversationMessage, MessageRole,
    RuntimeError, TokenUsage,
};
use claw_tools::ToolSpec;
use serde_json::Value;

use crate::sse::SseParser;
use crate::types::ProviderConfig;

pub struct AnthropicProvider {
    runtime: tokio::runtime::Runtime,
    client: reqwest::Client,
    config: ProviderConfig,
}

impl AnthropicProvider {
    pub fn new(config: ProviderConfig) -> Result<Self, RuntimeError> {
        Ok(Self {
            runtime: tokio::runtime::Runtime::new()
                .map_err(|e| RuntimeError::new(e.to_string()))?,
            client: reqwest::Client::new(),
            config,
        })
    }

    pub fn from_env(model: String, max_tokens: u32, tools: Vec<ToolSpec>) -> Result<Self, RuntimeError> {
        let api_key = std::env::var("ANTHROPIC_API_KEY")
            .or_else(|_| std::env::var("ANTHROPIC_AUTH_TOKEN"))
            .map_err(|_| RuntimeError::new("ANTHROPIC_API_KEY not set"))?;
        let base_url = std::env::var("ANTHROPIC_BASE_URL")
            .unwrap_or_else(|_| "https://api.anthropic.com".to_string());

        Self::new(ProviderConfig {
            api_key,
            base_url,
            model,
            max_tokens,
            tool_specs: tools,
        })
    }
}

impl ApiClient for AnthropicProvider {
    fn stream(&mut self, request: ApiRequest) -> Result<Vec<AssistantEvent>, RuntimeError> {
        let tool_defs: Vec<Value> = self
            .config
            .tool_specs
            .iter()
            .map(|spec| {
                serde_json::json!({
                    "name": spec.name,
                    "description": spec.description,
                    "input_schema": spec.parameters
                })
            })
            .collect();

        let messages = convert_messages(&request.messages);
        let system = if request.system_prompt.is_empty() {
            None
        } else {
            Some(request.system_prompt.join("\n\n"))
        };

        let mut body = serde_json::json!({
            "model": self.config.model,
            "max_tokens": self.config.max_tokens,
            "messages": messages,
            "stream": true
        });

        if let Some(sys) = system {
            body["system"] = Value::String(sys);
        }
        if !tool_defs.is_empty() {
            body["tools"] = Value::Array(tool_defs);
            body["tool_choice"] = serde_json::json!({"type": "auto"});
        }

        let url = format!("{}/v1/messages", self.config.base_url.trim_end_matches('/'));
        let api_key = self.config.api_key.clone();

        self.runtime.block_on(async {
            let response = self
                .client
                .post(&url)
                .header("x-api-key", &api_key)
                .header("anthropic-version", "2023-06-01")
                .header("content-type", "application/json")
                .json(&body)
                .send()
                .await
                .map_err(|e| RuntimeError::new(format!("HTTP request failed: {e}")))?;

            if !response.status().is_success() {
                let status = response.status();
                let body = response
                    .text()
                    .await
                    .unwrap_or_else(|_| String::new());
                return Err(RuntimeError::new(format!(
                    "Anthropic API error {status}: {body}"
                )));
            }

            let mut parser = SseParser::new();
            let mut events = Vec::new();
            let mut pending_tool: Option<(String, String, String)> = None;
            let mut saw_stop = false;
            let mut stdout = io::stdout();

            let mut stream = response;
            while let Some(chunk) = stream
                .chunk()
                .await
                .map_err(|e| RuntimeError::new(e.to_string()))?
            {
                for payload in parser.push(&chunk) {
                    parse_anthropic_event(
                        &payload,
                        &mut events,
                        &mut pending_tool,
                        &mut saw_stop,
                        &mut stdout,
                    )?;
                }
            }

            for payload in parser.finish() {
                parse_anthropic_event(
                    &payload,
                    &mut events,
                    &mut pending_tool,
                    &mut saw_stop,
                    &mut stdout,
                )?;
            }

            if let Some((id, name, input)) = pending_tool.take() {
                events.push(AssistantEvent::ToolUse { id, name, input });
            }

            if !saw_stop
                && events.iter().any(|e| {
                    matches!(e, AssistantEvent::TextDelta(t) if !t.is_empty())
                        || matches!(e, AssistantEvent::ToolUse { .. })
                })
            {
                events.push(AssistantEvent::MessageStop);
            }

            Ok(events)
        })
    }
}

fn parse_anthropic_event(
    payload: &str,
    events: &mut Vec<AssistantEvent>,
    pending_tool: &mut Option<(String, String, String)>,
    saw_stop: &mut bool,
    out: &mut impl Write,
) -> Result<(), RuntimeError> {
    let v: Value = serde_json::from_str(payload)
        .map_err(|e| RuntimeError::new(format!("invalid JSON in SSE: {e}")))?;

    let event_type = v["type"].as_str().unwrap_or("");
    match event_type {
        "message_start" => {
            if let Some(usage) = v.pointer("/message/usage") {
                if let (Some(inp), Some(out)) =
                    (usage["input_tokens"].as_u64(), usage["output_tokens"].as_u64())
                {
                    events.push(AssistantEvent::Usage(TokenUsage {
                        input_tokens: inp as u32,
                        output_tokens: out as u32,
                        cache_creation_input_tokens: usage["cache_creation_input_tokens"]
                            .as_u64()
                            .unwrap_or(0) as u32,
                        cache_read_input_tokens: usage["cache_read_input_tokens"]
                            .as_u64()
                            .unwrap_or(0) as u32,
                    }));
                }
            }
        }
        "content_block_start" => {
            let block = &v["content_block"];
            match block["type"].as_str() {
                Some("text") => {
                    if let Some(text) = block["text"].as_str() {
                        if !text.is_empty() {
                            let _ = write!(out, "{text}");
                            let _ = out.flush();
                            events.push(AssistantEvent::TextDelta(text.to_string()));
                        }
                    }
                }
                Some("tool_use") => {
                    let id = block["id"].as_str().unwrap_or("").to_string();
                    let name = block["name"].as_str().unwrap_or("").to_string();
                    *pending_tool = Some((id, name, String::new()));
                }
                _ => {}
            }
        }
        "content_block_delta" => {
            let delta = &v["delta"];
            match delta["type"].as_str() {
                Some("text_delta") => {
                    if let Some(text) = delta["text"].as_str() {
                        if !text.is_empty() {
                            let _ = write!(out, "{text}");
                            let _ = out.flush();
                            events.push(AssistantEvent::TextDelta(text.to_string()));
                        }
                    }
                }
                Some("input_json_delta") => {
                    if let Some(partial) = delta["partial_json"].as_str() {
                        if let Some((_, _, ref mut input)) = pending_tool {
                            input.push_str(partial);
                        }
                    }
                }
                _ => {}
            }
        }
        "content_block_stop" => {
            if let Some((id, name, input)) = pending_tool.take() {
                events.push(AssistantEvent::ToolUse { id, name, input });
            }
        }
        "message_delta" => {
            if let Some(usage) = v.get("usage") {
                if let (Some(inp), Some(outp)) =
                    (usage["input_tokens"].as_u64(), usage["output_tokens"].as_u64())
                {
                    events.push(AssistantEvent::Usage(TokenUsage {
                        input_tokens: inp as u32,
                        output_tokens: outp as u32,
                        ..Default::default()
                    }));
                }
            }
        }
        "message_stop" => {
            *saw_stop = true;
            events.push(AssistantEvent::MessageStop);
        }
        _ => {}
    }

    Ok(())
}

fn convert_messages(messages: &[ConversationMessage]) -> Vec<Value> {
    messages
        .iter()
        .filter_map(|msg| {
            let role = match msg.role {
                MessageRole::System | MessageRole::User | MessageRole::Tool => "user",
                MessageRole::Assistant => "assistant",
            };

            let content: Vec<Value> = msg
                .blocks
                .iter()
                .map(|block| match block {
                    ContentBlock::Text { text } => {
                        serde_json::json!({"type": "text", "text": text})
                    }
                    ContentBlock::ToolUse { id, name, input } => {
                        let input_val: Value = serde_json::from_str(input)
                            .unwrap_or_else(|_| serde_json::json!({"raw": input}));
                        serde_json::json!({
                            "type": "tool_use",
                            "id": id,
                            "name": name,
                            "input": input_val
                        })
                    }
                    ContentBlock::ToolResult {
                        tool_use_id,
                        output,
                        is_error,
                        ..
                    } => {
                        serde_json::json!({
                            "type": "tool_result",
                            "tool_use_id": tool_use_id,
                            "content": [{"type": "text", "text": output}],
                            "is_error": is_error
                        })
                    }
                })
                .collect();

            if content.is_empty() {
                None
            } else {
                Some(serde_json::json!({
                    "role": role,
                    "content": content
                }))
            }
        })
        .collect()
}
