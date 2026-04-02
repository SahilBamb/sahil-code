use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionMode {
    Allow,
    Deny,
    Prompt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionRequest {
    pub tool_name: String,
    pub input: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionPromptDecision {
    Allow,
    Deny { reason: String },
}

pub trait PermissionPrompter {
    fn decide(&mut self, request: &PermissionRequest) -> PermissionPromptDecision;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionOutcome {
    Allow,
    Deny { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionPolicy {
    default_mode: PermissionMode,
    tool_modes: BTreeMap<String, PermissionMode>,
}

impl PermissionPolicy {
    #[must_use]
    pub fn new(default_mode: PermissionMode) -> Self {
        Self {
            default_mode,
            tool_modes: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn with_tool_mode(mut self, tool_name: impl Into<String>, mode: PermissionMode) -> Self {
        self.tool_modes.insert(tool_name.into(), mode);
        self
    }

    #[must_use]
    pub fn mode_for(&self, tool_name: &str) -> PermissionMode {
        self.tool_modes
            .get(tool_name)
            .copied()
            .unwrap_or(self.default_mode)
    }

    #[must_use]
    pub fn authorize(
        &self,
        tool_name: &str,
        input: &str,
        mut prompter: Option<&mut dyn PermissionPrompter>,
    ) -> PermissionOutcome {
        match self.mode_for(tool_name) {
            PermissionMode::Allow => PermissionOutcome::Allow,
            PermissionMode::Deny => PermissionOutcome::Deny {
                reason: format!("tool '{tool_name}' denied by permission policy"),
            },
            PermissionMode::Prompt => match prompter.as_mut() {
                Some(prompter) => match prompter.decide(&PermissionRequest {
                    tool_name: tool_name.to_string(),
                    input: input.to_string(),
                }) {
                    PermissionPromptDecision::Allow => PermissionOutcome::Allow,
                    PermissionPromptDecision::Deny { reason } => {
                        PermissionOutcome::Deny { reason }
                    }
                },
                None => PermissionOutcome::Deny {
                    reason: format!("tool '{tool_name}' requires interactive approval"),
                },
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct AllowAll;
    impl PermissionPrompter for AllowAll {
        fn decide(&mut self, _: &PermissionRequest) -> PermissionPromptDecision {
            PermissionPromptDecision::Allow
        }
    }

    #[test]
    fn per_tool_overrides() {
        let policy = PermissionPolicy::new(PermissionMode::Deny)
            .with_tool_mode("bash", PermissionMode::Prompt);

        assert_eq!(
            policy.authorize("bash", "echo hi", Some(&mut AllowAll)),
            PermissionOutcome::Allow
        );
        assert!(matches!(
            policy.authorize("edit_file", "x", None),
            PermissionOutcome::Deny { .. }
        ));
    }

    #[test]
    fn allow_mode_always_allows() {
        let policy = PermissionPolicy::new(PermissionMode::Allow);
        assert_eq!(
            policy.authorize("bash", "rm -rf /", None),
            PermissionOutcome::Allow
        );
    }

    #[test]
    fn deny_mode_always_denies() {
        let policy = PermissionPolicy::new(PermissionMode::Deny);
        let result = policy.authorize("read_file", "test.txt", None);
        assert!(matches!(result, PermissionOutcome::Deny { .. }));
    }

    #[test]
    fn prompt_without_prompter_denies() {
        let policy = PermissionPolicy::new(PermissionMode::Prompt);
        let result = policy.authorize("bash", "pwd", None);
        assert!(matches!(result, PermissionOutcome::Deny { .. }));
    }

    struct DenyAll;
    impl PermissionPrompter for DenyAll {
        fn decide(&mut self, _: &PermissionRequest) -> PermissionPromptDecision {
            PermissionPromptDecision::Deny { reason: "nope".to_string() }
        }
    }

    #[test]
    fn prompt_with_deny_prompter_denies() {
        let policy = PermissionPolicy::new(PermissionMode::Prompt);
        let result = policy.authorize("bash", "pwd", Some(&mut DenyAll));
        match result {
            PermissionOutcome::Deny { reason } => assert_eq!(reason, "nope"),
            _ => panic!("expected deny"),
        }
    }

    #[test]
    fn mode_for_returns_default_for_unknown_tool() {
        let policy = PermissionPolicy::new(PermissionMode::Prompt)
            .with_tool_mode("bash", PermissionMode::Allow);
        assert_eq!(policy.mode_for("bash"), PermissionMode::Allow);
        assert_eq!(policy.mode_for("unknown"), PermissionMode::Prompt);
    }
}
