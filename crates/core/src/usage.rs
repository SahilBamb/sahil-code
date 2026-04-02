use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input_tokens: u32,
    pub output_tokens: u32,
    #[serde(default)]
    pub cache_creation_input_tokens: u32,
    #[serde(default)]
    pub cache_read_input_tokens: u32,
}

impl TokenUsage {
    #[must_use]
    pub const fn total_tokens(&self) -> u32 {
        self.input_tokens + self.output_tokens
    }
}

impl std::ops::Add for TokenUsage {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self {
            input_tokens: self.input_tokens + rhs.input_tokens,
            output_tokens: self.output_tokens + rhs.output_tokens,
            cache_creation_input_tokens: self.cache_creation_input_tokens
                + rhs.cache_creation_input_tokens,
            cache_read_input_tokens: self.cache_read_input_tokens + rhs.cache_read_input_tokens,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct UsageTracker {
    entries: Vec<TokenUsage>,
}

impl UsageTracker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, usage: TokenUsage) {
        self.entries.push(usage);
    }

    #[must_use]
    pub fn turns(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn cumulative_usage(&self) -> TokenUsage {
        self.entries.iter().copied().fold(TokenUsage::default(), |a, b| a + b)
    }

    pub fn from_session(session: &crate::session::Session) -> Self {
        let mut tracker = Self::new();
        for msg in &session.messages {
            if let Some(usage) = msg.usage {
                tracker.record(usage);
            }
        }
        tracker
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_cumulative_usage() {
        let mut tracker = UsageTracker::new();
        tracker.record(TokenUsage {
            input_tokens: 10,
            output_tokens: 5,
            ..Default::default()
        });
        tracker.record(TokenUsage {
            input_tokens: 20,
            output_tokens: 10,
            ..Default::default()
        });
        assert_eq!(tracker.turns(), 2);
        assert_eq!(tracker.cumulative_usage().total_tokens(), 45);
    }

    #[test]
    fn empty_tracker_is_zero() {
        let tracker = UsageTracker::new();
        assert_eq!(tracker.turns(), 0);
        assert_eq!(tracker.cumulative_usage().total_tokens(), 0);
    }

    #[test]
    fn from_session_restores_usage() {
        use crate::session::{ContentBlock, ConversationMessage, Session};

        let mut session = Session::new();
        session.messages.push(ConversationMessage::assistant_with_usage(
            vec![ContentBlock::Text { text: "hi".into() }],
            Some(TokenUsage {
                input_tokens: 100,
                output_tokens: 50,
                ..Default::default()
            }),
        ));
        session.messages.push(ConversationMessage::user_text("question"));

        let tracker = UsageTracker::from_session(&session);
        assert_eq!(tracker.turns(), 1);
        assert_eq!(tracker.cumulative_usage().input_tokens, 100);
    }

    #[test]
    fn token_usage_add() {
        let a = TokenUsage {
            input_tokens: 10,
            output_tokens: 5,
            cache_creation_input_tokens: 2,
            cache_read_input_tokens: 1,
        };
        let b = TokenUsage {
            input_tokens: 3,
            output_tokens: 7,
            cache_creation_input_tokens: 1,
            cache_read_input_tokens: 4,
        };
        let c = a + b;
        assert_eq!(c.input_tokens, 13);
        assert_eq!(c.output_tokens, 12);
        assert_eq!(c.cache_creation_input_tokens, 3);
        assert_eq!(c.cache_read_input_tokens, 5);
    }
}
