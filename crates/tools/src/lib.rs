pub mod bash;
pub mod diff_files;
pub mod edit_file;
pub mod glob_search;
pub mod grep_search;
pub mod list_directory;
pub mod middleware;
pub mod read_file;
pub mod web_fetch;
pub mod write_file;

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub parameters: Value,
}

/// Trait that all tools implement.
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;
    fn execute(&self, input: &Value) -> Result<ToolOutput, String>;
}

/// Structured tool output with typed metadata.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ToolOutput {
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
}

impl ToolOutput {
    pub fn text(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            metadata: None,
        }
    }

    pub fn with_metadata(content: impl Into<String>, metadata: Value) -> Self {
        Self {
            content: content.into(),
            metadata: Some(metadata),
        }
    }

    pub fn to_string_for_model(&self) -> String {
        self.content.clone()
    }
}

/// Registry of tools keyed by name.
pub struct ToolRegistry {
    tools: Vec<Box<dyn Tool>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self { tools: Vec::new() }
    }

    pub fn register(&mut self, tool: impl Tool + 'static) {
        self.tools.push(Box::new(tool));
    }

    pub fn all_specs(&self) -> Vec<ToolSpec> {
        self.tools.iter().map(|t| t.spec()).collect()
    }

    pub fn execute(&self, name: &str, input: &Value) -> Result<ToolOutput, String> {
        for tool in &self.tools {
            if tool.spec().name == name {
                return tool.execute(input);
            }
        }
        Err(format!("unsupported tool: {name}"))
    }

    pub fn has_tool(&self, name: &str) -> bool {
        self.tools.iter().any(|t| t.spec().name == name)
    }
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Build a registry with all built-in tools.
pub fn default_registry() -> ToolRegistry {
    let mut reg = ToolRegistry::new();
    reg.register(bash::BashTool);
    reg.register(read_file::ReadFileTool);
    reg.register(write_file::WriteFileTool);
    reg.register(edit_file::EditFileTool);
    reg.register(glob_search::GlobSearchTool);
    reg.register(grep_search::GrepSearchTool);
    reg.register(list_directory::ListDirectoryTool);
    reg.register(diff_files::DiffFilesTool);
    reg.register(web_fetch::WebFetchTool);
    reg
}

// Legacy API kept for backward compatibility
pub fn all_tool_specs() -> Vec<ToolSpec> {
    default_registry().all_specs()
}

pub fn execute_tool(name: &str, input: &Value) -> Result<String, String> {
    default_registry()
        .execute(name, input)
        .map(|o| o.content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_finds_all_tools() {
        let reg = default_registry();
        let specs = reg.all_specs();
        assert!(specs.len() >= 6);
        assert!(reg.has_tool("bash"));
        assert!(reg.has_tool("read_file"));
        assert!(!reg.has_tool("nonexistent"));
    }

    #[test]
    fn registry_dispatches() {
        let reg = default_registry();
        let result = reg.execute("bash", &serde_json::json!({"command": "echo ok"}));
        assert!(result.is_ok());
    }

    #[test]
    fn registry_rejects_unknown() {
        let reg = default_registry();
        let result = reg.execute("unknown_tool", &serde_json::json!({}));
        assert!(result.is_err());
    }

    #[test]
    fn tool_output_text() {
        let o = ToolOutput::text("hello");
        assert_eq!(o.to_string_for_model(), "hello");
        assert!(o.metadata.is_none());
    }

    #[test]
    fn tool_output_with_metadata() {
        let o = ToolOutput::with_metadata("content", serde_json::json!({"key": "value"}));
        assert!(o.metadata.is_some());
    }
}
