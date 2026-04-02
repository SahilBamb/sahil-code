use std::io::{self, Write};

use claw_core::{
    ApiClient, ApiRequest, AssistantEvent, ContentBlock, ConversationMessage, MessageRole,
    RuntimeError, TokenUsage,
};
use claw_tools::ToolSpec;
use serde_json::Value;

use crate::sse::SseParser;
use crate::types::ProviderConfig;

/// Provider for OpenAI Chat Completions API.
/// Also works with any OpenAI-compatible endpoint (Ollama, LM Studio,
/// vLLM, Together, Groq, etc.).
pub struct OpenAIProvider {
    runtime: tokio::runtime::Runtime,
    client: reqwest::Client,
    config: ProviderConfig,
}

impl OpenAIProvider {
    pub fn new(config: ProviderConfig) -> Result<Self, RuntimeError> {
        Ok(Self {
            runtime: tokio::runtime::Runtime::new()
                .map_err(|e| RuntimeError::new(e.to_string()))?,
            client: reqwest::Client::new(),
            config,
        })
    }

    pub fn from_env(model: String, max_tokens: u32, tools: Vec<ToolSpec>) -> Result<Self, RuntimeError> {
        let api_key = std::env::var("OPENAI_API_KEY")
            .map_err(|_| RuntimeError::new("OPENAI_API_KEY not set"))?;
        let base_url = std::env::var("OPENAI_BASE_URL")
            .unwrap_or_else(|_| "https://api.openai.com".to_string());

        Self::new(ProviderConfig {
            api_key,
            base_url,
            model,
            max_tokens,
            tool_specs: tools,
        })
    }
}

impl ApiClient for OpenAIProvider {
    fn stream(&mut self, request: ApiRequest) -> Result<Vec<AssistantEvent>, RuntimeError> {
        let tool_defs: Vec<Value> = self
            .config
            .tool_specs
            .iter()
            .map(|spec| {
                serde_json::json!({
                    "type": "function",
                    "function": {
                        "name": spec.name,
                        "description": spec.description,
                        "parameters": spec.parameters
                    }
                })
            })
            .collect();

        let mut messages = Vec::new();

        if !request.system_prompt.is_empty() {
            messages.push(serde_json::json!({
                "role": "system",
                "content": request.system_prompt.join("\n\n")
            }));
        }

        for msg in convert_messages(&request.messages) {
            messages.push(msg);
        }

        let mut body = serde_json::json!({
            "model": self.config.model,
            "max_tokens": self.config.max_tokens,
            "messages": messages,
            "stream": true
        });

        if !tool_defs.is_empty() {
            body["tools"] = Value::Array(tool_defs);
            body["tool_choice"] = Value::String("auto".to_string());
        }

        let url = format!(
            "{}/v1/chat/completions",
            self.config.base_url.trim_end_matches('/')
        );
        let api_key = self.config.api_key.clone();

        self.runtime.block_on(async {
            let response = self
                .client
                .post(&url)
                .header("Authorization", format!("Bearer {api_key}"))
                .header("content-type", "application/json")
                .json(&body)
                .send()
                .await
                .map_err(|e| RuntimeError::new(format!("HTTP request failed: {e}")))?;

            if !response.status().is_success() {
                let status = response.status();
                let body = response.text().await.unwrap_or_default();
                return Err(RuntimeError::new(format!(
                    "OpenAI API error {status}: {body}"
                )));
            }

            let mut parser = SseParser::new();
            let mut events = Vec::new();
            let mut text_buf = String::new();
            let mut tool_calls: Vec<ToolCallAccumulator> = Vec::new();
            let mut usage_event: Option<TokenUsage> = None;
            let mut stdout = io::stdout();

            let mut stream = response;
            while let Some(chunk) = stream
                .chunk()
                .await
                .map_err(|e| RuntimeError::new(e.to_string()))?
            {
                for payload in parser.push(&chunk) {
                    parse_openai_chunk(
                        &payload,
                        &mut text_buf,
                        &mut tool_calls,
                        &mut usage_event,
                        &mut stdout,
                    )?;
                }
            }

            for payload in parser.finish() {
                parse_openai_chunk(
                    &payload,
                    &mut text_buf,
                    &mut tool_calls,
                    &mut usage_event,
                    &mut stdout,
                )?;
            }

            if !text_buf.is_empty() {
                events.push(AssistantEvent::TextDelta(std::mem::take(&mut text_buf)));
            }

            for tc in tool_calls {
                events.push(AssistantEvent::ToolUse {
                    id: tc.id,
                    name: tc.name,
                    input: tc.arguments,
                });
            }

            if let Some(usage) = usage_event {
                events.push(AssistantEvent::Usage(usage));
            }

            events.push(AssistantEvent::MessageStop);
            Ok(events)
        })
    }
}

#[derive(Debug, Default)]
struct ToolCallAccumulator {
    id: String,
    name: String,
    arguments: String,
}

fn parse_openai_chunk(
    payload: &str,
    text_buf: &mut String,
    tool_calls: &mut Vec<ToolCallAccumulator>,
    usage: &mut Option<TokenUsage>,
    out: &mut impl Write,
) -> Result<(), RuntimeError> {
    let v: Value = serde_json::from_str(payload)
        .map_err(|e| RuntimeError::new(format!("invalid JSON in SSE: {e}")))?;

    if let Some(choices) = v["choices"].as_array() {
        for choice in choices {
            let delta = &choice["delta"];

            if let Some(content) = delta["content"].as_str() {
                if !content.is_empty() {
                    let _ = write!(out, "{content}");
                    let _ = out.flush();
                    text_buf.push_str(content);
                }
            }

            if let Some(tcs) = delta["tool_calls"].as_array() {
                for tc in tcs {
                    let index = tc["index"].as_u64().unwrap_or(0) as usize;

                    while tool_calls.len() <= index {
                        tool_calls.push(ToolCallAccumulator::default());
                    }

                    if let Some(id) = tc["id"].as_str() {
                        tool_calls[index].id = id.to_string();
                    }
                    if let Some(func) = tc.get("function") {
                        if let Some(name) = func["name"].as_str() {
                            tool_calls[index].name = name.to_string();
                        }
                        if let Some(args) = func["arguments"].as_str() {
                            tool_calls[index].arguments.push_str(args);
                        }
                    }
                }
            }
        }
    }

    if let Some(u) = v.get("usage") {
        if let (Some(inp), Some(outp)) = (
            u["prompt_tokens"].as_u64(),
            u["completion_tokens"].as_u64(),
        ) {
            *usage = Some(TokenUsage {
                input_tokens: inp as u32,
                output_tokens: outp as u32,
                ..Default::default()
            });
        }
    }

    Ok(())
}

fn convert_messages(messages: &[ConversationMessage]) -> Vec<Value> {
    let mut result = Vec::new();

    for msg in messages {
        match msg.role {
            MessageRole::User => {
                let text = msg
                    .blocks
                    .iter()
                    .filter_map(|b| match b {
                        ContentBlock::Text { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                if !text.is_empty() {
                    result.push(serde_json::json!({"role": "user", "content": text}));
                }
            }
            MessageRole::Assistant => {
                let mut content_text = String::new();
                let mut tool_calls = Vec::new();

                for block in &msg.blocks {
                    match block {
                        ContentBlock::Text { text } => content_text.push_str(text),
                        ContentBlock::ToolUse { id, name, input } => {
                            let args: Value = serde_json::from_str(input)
                                .unwrap_or_else(|_| Value::String(input.clone()));
                            let args_str = if args.is_string() {
                                args.as_str().unwrap_or("").to_string()
                            } else {
                                serde_json::to_string(&args).unwrap_or_default()
                            };
                            tool_calls.push(serde_json::json!({
                                "id": id,
                                "type": "function",
                                "function": {
                                    "name": name,
                                    "arguments": args_str
                                }
                            }));
                        }
                        _ => {}
                    }
                }

                let mut assistant_msg = serde_json::json!({"role": "assistant"});
                if !content_text.is_empty() {
                    assistant_msg["content"] = Value::String(content_text);
                }
                if !tool_calls.is_empty() {
                    assistant_msg["tool_calls"] = Value::Array(tool_calls);
                }
                result.push(assistant_msg);
            }
            MessageRole::Tool => {
                for block in &msg.blocks {
                    if let ContentBlock::ToolResult {
                        tool_use_id,
                        output,
                        ..
                    } = block
                    {
                        result.push(serde_json::json!({
                            "role": "tool",
                            "tool_call_id": tool_use_id,
                            "content": output
                        }));
                    }
                }
            }
            MessageRole::System => {
                let text = msg
                    .blocks
                    .iter()
                    .filter_map(|b| match b {
                        ContentBlock::Text { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                if !text.is_empty() {
                    result.push(serde_json::json!({"role": "system", "content": text}));
                }
            }
        }
    }

    result
}
