use crate::session::{ContentBlock, ConversationMessage, MessageRole, Session};

#[derive(Debug, Clone)]
pub struct CompactionConfig {
    pub preserve_recent_messages: usize,
    pub max_estimated_tokens: usize,
}

impl Default for CompactionConfig {
    fn default() -> Self {
        Self {
            preserve_recent_messages: 4,
            max_estimated_tokens: 100_000,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CompactionResult {
    pub compacted_session: Session,
    pub removed_message_count: usize,
    pub summary: String,
}

/// Rough token estimate: ~4 chars per token.
#[must_use]
pub fn estimate_session_tokens(session: &Session) -> usize {
    session
        .messages
        .iter()
        .map(|msg| {
            msg.blocks
                .iter()
                .map(|b| match b {
                    ContentBlock::Text { text } => text.len(),
                    ContentBlock::ToolUse { input, .. } => input.len(),
                    ContentBlock::ToolResult { output, .. } => output.len(),
                })
                .sum::<usize>()
        })
        .sum::<usize>()
        / 4
}

#[must_use]
pub fn should_compact(session: &Session, config: &CompactionConfig) -> bool {
    estimate_session_tokens(session) > config.max_estimated_tokens
}

#[must_use]
pub fn compact_session(session: &Session, config: CompactionConfig) -> CompactionResult {
    let total = session.messages.len();
    let keep = config.preserve_recent_messages.min(total);
    let remove_count = total.saturating_sub(keep);

    if remove_count == 0 {
        return CompactionResult {
            compacted_session: session.clone(),
            removed_message_count: 0,
            summary: "No messages to compact.".to_string(),
        };
    }

    let removed = &session.messages[..remove_count];
    let summary = build_summary(removed);

    let mut messages = vec![ConversationMessage {
        role: MessageRole::System,
        blocks: vec![ContentBlock::Text {
            text: format!("Conversation summary (compacted): {summary}"),
        }],
        usage: None,
    }];
    messages.extend_from_slice(&session.messages[remove_count..]);

    CompactionResult {
        compacted_session: Session {
            version: session.version,
            messages,
        },
        removed_message_count: remove_count,
        summary,
    }
}

fn build_summary(messages: &[ConversationMessage]) -> String {
    let user_count = messages
        .iter()
        .filter(|m| m.role == MessageRole::User)
        .count();
    let tool_count = messages
        .iter()
        .filter(|m| m.role == MessageRole::Tool)
        .count();
    let assistant_count = messages
        .iter()
        .filter(|m| m.role == MessageRole::Assistant)
        .count();

    format!(
        "Conversation summary: {user_count} user messages, {assistant_count} assistant messages, {tool_count} tool results compacted."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compacts_old_messages() {
        let mut session = Session::new();
        for i in 0..6 {
            session.messages.push(ConversationMessage::user_text(format!("msg {i}")));
            session.messages.push(ConversationMessage::assistant(vec![
                ContentBlock::Text { text: format!("reply {i}") },
            ]));
        }

        let result = compact_session(
            &session,
            CompactionConfig {
                preserve_recent_messages: 4,
                max_estimated_tokens: 1,
            },
        );

        assert_eq!(result.removed_message_count, 8);
        assert_eq!(result.compacted_session.messages.len(), 5);
        assert_eq!(result.compacted_session.messages[0].role, MessageRole::System);
    }

    #[test]
    fn no_compact_when_few_messages() {
        let mut session = Session::new();
        session.messages.push(ConversationMessage::user_text("hi"));
        session.messages.push(ConversationMessage::assistant(vec![
            ContentBlock::Text { text: "hello".into() },
        ]));

        let result = compact_session(
            &session,
            CompactionConfig {
                preserve_recent_messages: 10,
                max_estimated_tokens: 1,
            },
        );

        assert_eq!(result.removed_message_count, 0);
        assert_eq!(result.compacted_session.messages.len(), 2);
    }

    #[test]
    fn should_compact_respects_threshold() {
        let mut session = Session::new();
        let config = CompactionConfig {
            preserve_recent_messages: 2,
            max_estimated_tokens: 10,
        };
        assert!(!should_compact(&session, &config));

        for _ in 0..100 {
            session.messages.push(ConversationMessage::user_text("a".repeat(100)));
        }
        assert!(should_compact(&session, &config));
    }

    #[test]
    fn estimate_session_tokens_works() {
        let mut session = Session::new();
        session.messages.push(ConversationMessage::user_text("hello world"));
        let tokens = estimate_session_tokens(&session);
        assert_eq!(tokens, "hello world".len() / 4);
    }

    #[test]
    fn summary_includes_role_counts() {
        let messages = vec![
            ConversationMessage::user_text("q1"),
            ConversationMessage::assistant(vec![ContentBlock::Text { text: "a1".into() }]),
            ConversationMessage::tool_result("t1", "bash", "ok", false),
        ];
        let summary = build_summary(&messages);
        assert!(summary.contains("1 user messages"));
        assert!(summary.contains("1 assistant messages"));
        assert!(summary.contains("1 tool results"));
    }
}
