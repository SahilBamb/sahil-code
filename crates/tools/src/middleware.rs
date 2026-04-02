use serde_json::Value;
use std::time::Instant;

use crate::ToolOutput;

/// Hook called before tool execution.
pub trait PreHook: Send + Sync {
    fn before(&self, tool_name: &str, input: &Value) -> Result<(), String>;
}

/// Hook called after tool execution.
pub trait PostHook: Send + Sync {
    fn after(&self, tool_name: &str, input: &Value, output: &ToolOutput, duration_ms: u64);
}

/// Wraps a ToolRegistry with pre/post hooks.
pub struct MiddlewareStack {
    pre_hooks: Vec<Box<dyn PreHook>>,
    post_hooks: Vec<Box<dyn PostHook>>,
}

impl MiddlewareStack {
    pub fn new() -> Self {
        Self {
            pre_hooks: Vec::new(),
            post_hooks: Vec::new(),
        }
    }

    pub fn add_pre_hook(&mut self, hook: impl PreHook + 'static) {
        self.pre_hooks.push(Box::new(hook));
    }

    pub fn add_post_hook(&mut self, hook: impl PostHook + 'static) {
        self.post_hooks.push(Box::new(hook));
    }

    pub fn run_pre(&self, tool_name: &str, input: &Value) -> Result<(), String> {
        for hook in &self.pre_hooks {
            hook.before(tool_name, input)?;
        }
        Ok(())
    }

    pub fn run_post(&self, tool_name: &str, input: &Value, output: &ToolOutput, duration_ms: u64) {
        for hook in &self.post_hooks {
            hook.after(tool_name, input, output, duration_ms);
        }
    }

    /// Execute a tool through the middleware pipeline.
    pub fn execute(
        &self,
        registry: &crate::ToolRegistry,
        tool_name: &str,
        input: &Value,
    ) -> Result<ToolOutput, String> {
        self.run_pre(tool_name, input)?;

        let start = Instant::now();
        let result = registry.execute(tool_name, input)?;
        let duration_ms = start.elapsed().as_millis() as u64;

        self.run_post(tool_name, input, &result, duration_ms);
        Ok(result)
    }
}

impl Default for MiddlewareStack {
    fn default() -> Self {
        Self::new()
    }
}

/// A simple logging post-hook for debugging.
pub struct TimingHook;

impl PostHook for TimingHook {
    fn after(&self, tool_name: &str, _input: &Value, _output: &ToolOutput, duration_ms: u64) {
        eprintln!("[timing] {tool_name} completed in {duration_ms}ms");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct RecordingPreHook {
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl PreHook for RecordingPreHook {
        fn before(&self, tool_name: &str, _input: &Value) -> Result<(), String> {
            self.calls.lock().unwrap().push(tool_name.to_string());
            Ok(())
        }
    }

    struct RecordingPostHook {
        calls: Arc<Mutex<Vec<(String, u64)>>>,
    }

    impl PostHook for RecordingPostHook {
        fn after(&self, tool_name: &str, _input: &Value, _output: &ToolOutput, duration_ms: u64) {
            self.calls
                .lock()
                .unwrap()
                .push((tool_name.to_string(), duration_ms));
        }
    }

    #[test]
    fn middleware_calls_hooks() {
        let pre_calls = Arc::new(Mutex::new(Vec::new()));
        let post_calls = Arc::new(Mutex::new(Vec::new()));

        let mut stack = MiddlewareStack::new();
        stack.add_pre_hook(RecordingPreHook {
            calls: pre_calls.clone(),
        });
        stack.add_post_hook(RecordingPostHook {
            calls: post_calls.clone(),
        });

        let registry = crate::default_registry();
        let result = stack.execute(
            &registry,
            "bash",
            &serde_json::json!({"command": "echo middleware"}),
        );
        assert!(result.is_ok());

        assert_eq!(pre_calls.lock().unwrap().len(), 1);
        assert_eq!(pre_calls.lock().unwrap()[0], "bash");
        assert_eq!(post_calls.lock().unwrap().len(), 1);
    }

    struct BlockingPreHook;
    impl PreHook for BlockingPreHook {
        fn before(&self, _tool_name: &str, _input: &Value) -> Result<(), String> {
            Err("blocked by policy".to_string())
        }
    }

    #[test]
    fn pre_hook_can_block_execution() {
        let mut stack = MiddlewareStack::new();
        stack.add_pre_hook(BlockingPreHook);

        let registry = crate::default_registry();
        let result = stack.execute(
            &registry,
            "bash",
            &serde_json::json!({"command": "echo blocked"}),
        );
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("blocked by policy"));
    }
}
