use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use crate::session::Session;

// ── HTTP API Types ──────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateSessionRequest {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub system_prompt: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateSessionResponse {
    pub session_id: String,
    pub created: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendMessageRequest {
    pub session_id: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendMessageResponse {
    pub session_id: String,
    pub assistant_text: String,
    pub tool_calls: Vec<ToolCallSummary>,
    pub usage: UsageSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallSummary {
    pub name: String,
    pub input_preview: String,
    pub output_preview: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageSummary {
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub total_tokens: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub session_id: String,
    pub message_count: usize,
    pub estimated_tokens: usize,
}

// ── Session Store ───────────────────────────────────────────────────

pub struct SessionStore {
    sessions: BTreeMap<String, Session>,
    next_id: u32,
}

impl SessionStore {
    pub fn new() -> Self {
        Self {
            sessions: BTreeMap::new(),
            next_id: 0,
        }
    }

    pub fn create(&mut self) -> String {
        let id = format!("session-{}", self.next_id);
        self.next_id += 1;
        self.sessions.insert(id.clone(), Session::new());
        id
    }

    pub fn get(&self, id: &str) -> Option<&Session> {
        self.sessions.get(id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Session> {
        self.sessions.get_mut(id)
    }

    pub fn delete(&mut self, id: &str) -> bool {
        self.sessions.remove(id).is_some()
    }

    pub fn list(&self) -> Vec<SessionInfo> {
        self.sessions
            .iter()
            .map(|(id, session)| SessionInfo {
                session_id: id.clone(),
                message_count: session.messages.len(),
                estimated_tokens: crate::compact::estimate_session_tokens(session),
            })
            .collect()
    }
}

impl Default for SessionStore {
    fn default() -> Self {
        Self::new()
    }
}

// ── SSE Event ───────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct SseEvent {
    pub event: String,
    pub data: Value,
}

impl SseEvent {
    pub fn text_delta(text: &str) -> Self {
        Self {
            event: "text_delta".into(),
            data: serde_json::json!({ "text": text }),
        }
    }

    pub fn tool_start(name: &str, id: &str) -> Self {
        Self {
            event: "tool_start".into(),
            data: serde_json::json!({ "name": name, "id": id }),
        }
    }

    pub fn tool_end(name: &str, output_preview: &str) -> Self {
        Self {
            event: "tool_end".into(),
            data: serde_json::json!({ "name": name, "output": output_preview }),
        }
    }

    pub fn done(usage: &UsageSummary) -> Self {
        Self {
            event: "done".into(),
            data: serde_json::to_value(usage).unwrap_or(Value::Null),
        }
    }

    pub fn to_sse_string(&self) -> String {
        let data = serde_json::to_string(&self.data).unwrap_or_default();
        format!("event: {}\ndata: {}\n\n", self.event, data)
    }
}

// ── Session Export ──────────────────────────────────────────────────

pub fn export_session_markdown(session: &Session) -> String {
    let mut output = String::from("# Claw Session\n\n");

    for msg in &session.messages {
        let role = match msg.role {
            crate::session::MessageRole::User => "**User**",
            crate::session::MessageRole::Assistant => "**Assistant**",
            crate::session::MessageRole::Tool => "**Tool**",
            crate::session::MessageRole::System => "**System**",
        };

        output.push_str(&format!("## {role}\n\n"));

        for block in &msg.blocks {
            match block {
                crate::session::ContentBlock::Text { text } => {
                    output.push_str(text);
                    output.push_str("\n\n");
                }
                crate::session::ContentBlock::ToolUse { name, input, .. } => {
                    output.push_str(&format!("**Tool call: `{name}`**\n\n```json\n{input}\n```\n\n"));
                }
                crate::session::ContentBlock::ToolResult { tool_name, output: result, is_error, .. } => {
                    let label = if *is_error { "Error" } else { "Result" };
                    let preview: String = result.chars().take(500).collect();
                    output.push_str(&format!("**{tool_name} {label}:**\n\n```\n{preview}\n```\n\n"));
                }
            }
        }
    }

    output
}

pub fn export_session_html(session: &Session) -> String {
    let md = export_session_markdown(session);
    format!(
        r#"<!DOCTYPE html>
<html><head><meta charset="utf-8"><title>Claw Session</title>
<style>
body {{ font-family: -apple-system, sans-serif; max-width: 800px; margin: 2em auto; padding: 0 1em; }}
pre {{ background: #f4f4f4; padding: 1em; overflow-x: auto; border-radius: 4px; }}
code {{ background: #f4f4f4; padding: 0.2em 0.4em; border-radius: 3px; }}
h2 {{ border-bottom: 1px solid #ddd; padding-bottom: 0.5em; }}
</style></head><body>
{md}
</body></html>"#
    )
}

// ── Headless / CI Mode ──────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeadlessConfig {
    pub auto_approve_tools: bool,
    pub max_turns: usize,
    pub output_format: HeadlessOutputFormat,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum HeadlessOutputFormat {
    Json,
    Ndjson,
    Text,
}

impl Default for HeadlessConfig {
    fn default() -> Self {
        Self {
            auto_approve_tools: true,
            max_turns: 10,
            output_format: HeadlessOutputFormat::Json,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct HeadlessResult {
    pub success: bool,
    pub assistant_text: String,
    pub tool_calls: Vec<ToolCallSummary>,
    pub total_tokens: u32,
    pub turns: usize,
}

// ── JSON-RPC Protocol (LSP-inspired) ────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl JsonRpcResponse {
    pub fn success(id: Option<Value>, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn error(id: Option<Value>, code: i32, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
                data: None,
            }),
        }
    }
}

// ── WebSocket Message Types ─────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum WsClientMessage {
    #[serde(rename = "message")]
    UserMessage { text: String },
    #[serde(rename = "approve_tool")]
    ApproveTool { tool_call_id: String, approved: bool },
    #[serde(rename = "cancel")]
    Cancel,
    #[serde(rename = "ping")]
    Ping,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum WsServerMessage {
    #[serde(rename = "text_delta")]
    TextDelta { text: String },
    #[serde(rename = "tool_start")]
    ToolStart { name: String, id: String, input_preview: String },
    #[serde(rename = "tool_approval_required")]
    ToolApprovalRequired { tool_call_id: String, name: String, input: String },
    #[serde(rename = "tool_end")]
    ToolEnd { name: String, output_preview: String, is_error: bool },
    #[serde(rename = "turn_complete")]
    TurnComplete { usage: UsageSummary },
    #[serde(rename = "error")]
    Error { message: String },
    #[serde(rename = "pong")]
    Pong,
}

/// Known JSON-RPC methods for the claw protocol.
pub mod methods {
    pub const INITIALIZE: &str = "initialize";
    pub const SEND_MESSAGE: &str = "claw/sendMessage";
    pub const GET_SESSION: &str = "claw/getSession";
    pub const LIST_TOOLS: &str = "claw/listTools";
    pub const APPROVE_TOOL: &str = "claw/approveTool";
    pub const COMPACT: &str = "claw/compact";
    pub const SHUTDOWN: &str = "shutdown";
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{ContentBlock, ConversationMessage};

    #[test]
    fn session_store_crud() {
        let mut store = SessionStore::new();
        let id = store.create();
        assert!(store.get(&id).is_some());
        assert!(!store.list().is_empty());
        assert!(store.delete(&id));
        assert!(store.get(&id).is_none());
    }

    #[test]
    fn sse_event_formatting() {
        let event = SseEvent::text_delta("hello");
        let sse = event.to_sse_string();
        assert!(sse.starts_with("event: text_delta\n"));
        assert!(sse.contains("hello"));
    }

    #[test]
    fn export_markdown() {
        let mut session = Session::new();
        session.messages.push(ConversationMessage::user_text("Hi"));
        session.messages.push(ConversationMessage::assistant(vec![
            ContentBlock::Text { text: "Hello!".into() },
        ]));

        let md = export_session_markdown(&session);
        assert!(md.contains("**User**"));
        assert!(md.contains("Hello!"));
    }

    #[test]
    fn export_html() {
        let mut session = Session::new();
        session.messages.push(ConversationMessage::user_text("Test"));

        let html = export_session_html(&session);
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("Test"));
    }

    #[test]
    fn jsonrpc_roundtrip() {
        let req = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(Value::from(1)),
            method: methods::SEND_MESSAGE.into(),
            params: serde_json::json!({"message": "hello"}),
        };
        let json = serde_json::to_string(&req).unwrap();
        let parsed: JsonRpcRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.method, methods::SEND_MESSAGE);
    }

    #[test]
    fn jsonrpc_error_response() {
        let resp = JsonRpcResponse::error(Some(Value::from(1)), -32600, "invalid request");
        assert!(resp.error.is_some());
        assert!(resp.result.is_none());
    }

    #[test]
    fn jsonrpc_success_response() {
        let resp = JsonRpcResponse::success(Some(Value::from(1)), serde_json::json!({"ok": true}));
        assert!(resp.result.is_some());
        assert!(resp.error.is_none());
    }

    #[test]
    fn ws_client_message_roundtrip() {
        let msg = WsClientMessage::UserMessage {
            text: "hello".into(),
        };
        let json = serde_json::to_string(&msg).unwrap();
        assert!(json.contains("message"));
        let parsed: WsClientMessage = serde_json::from_str(&json).unwrap();
        match parsed {
            WsClientMessage::UserMessage { text } => assert_eq!(text, "hello"),
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn ws_server_message_roundtrip() {
        let msg = WsServerMessage::TextDelta {
            text: "world".into(),
        };
        let json = serde_json::to_string(&msg).unwrap();
        let parsed: WsServerMessage = serde_json::from_str(&json).unwrap();
        match parsed {
            WsServerMessage::TextDelta { text } => assert_eq!(text, "world"),
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn ws_tool_approval_flow() {
        let req = WsServerMessage::ToolApprovalRequired {
            tool_call_id: "tc-1".into(),
            name: "bash".into(),
            input: "{\"command\": \"ls\"}".into(),
        };
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains("tool_approval_required"));

        let resp = WsClientMessage::ApproveTool {
            tool_call_id: "tc-1".into(),
            approved: true,
        };
        let resp_json = serde_json::to_string(&resp).unwrap();
        assert!(resp_json.contains("approve_tool"));
    }

    #[test]
    fn headless_config_defaults() {
        let config = HeadlessConfig::default();
        assert!(config.auto_approve_tools);
        assert_eq!(config.max_turns, 10);
    }
}
