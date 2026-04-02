/// Describes what a model/provider supports.
#[derive(Debug, Clone)]
pub struct ModelCapabilities {
    pub supports_tools: bool,
    pub supports_streaming: bool,
    pub context_window: usize,
    pub max_output_tokens: usize,
}

impl Default for ModelCapabilities {
    fn default() -> Self {
        Self {
            supports_tools: true,
            supports_streaming: true,
            context_window: 128_000,
            max_output_tokens: 4096,
        }
    }
}

pub fn detect_capabilities(model: &str) -> ModelCapabilities {
    match model {
        m if m.contains("claude-3-5-sonnet") || m.contains("claude-sonnet-4") => ModelCapabilities {
            supports_tools: true,
            supports_streaming: true,
            context_window: 200_000,
            max_output_tokens: 8192,
        },
        m if m.contains("claude-3-opus") || m.contains("claude-opus-4") => ModelCapabilities {
            supports_tools: true,
            supports_streaming: true,
            context_window: 200_000,
            max_output_tokens: 4096,
        },
        m if m.contains("claude-3-5-haiku") || m.contains("claude-haiku-4") => ModelCapabilities {
            supports_tools: true,
            supports_streaming: true,
            context_window: 200_000,
            max_output_tokens: 8192,
        },
        m if m.contains("gpt-4o") => ModelCapabilities {
            supports_tools: true,
            supports_streaming: true,
            context_window: 128_000,
            max_output_tokens: 16_384,
        },
        m if m.contains("gpt-4-turbo") => ModelCapabilities {
            supports_tools: true,
            supports_streaming: true,
            context_window: 128_000,
            max_output_tokens: 4096,
        },
        m if m.contains("o1") => ModelCapabilities {
            supports_tools: false,
            supports_streaming: false,
            context_window: 200_000,
            max_output_tokens: 100_000,
        },
        _ => ModelCapabilities::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_claude_capabilities() {
        let caps = detect_capabilities("claude-sonnet-4-20250514");
        assert!(caps.supports_tools);
        assert!(caps.supports_streaming);
        assert_eq!(caps.context_window, 200_000);
    }

    #[test]
    fn detects_gpt4o_capabilities() {
        let caps = detect_capabilities("gpt-4o");
        assert!(caps.supports_tools);
        assert_eq!(caps.context_window, 128_000);
    }

    #[test]
    fn unknown_model_gets_defaults() {
        let caps = detect_capabilities("local-model-v1");
        assert!(caps.supports_tools);
        assert_eq!(caps.context_window, 128_000);
    }
}
