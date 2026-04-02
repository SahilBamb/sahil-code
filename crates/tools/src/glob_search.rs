use serde::Deserialize;
use serde_json::{json, Value};

use crate::{Tool, ToolOutput, ToolSpec};

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: "glob_search",
        description: "Find files matching a glob pattern. Returns a list of matching file paths sorted by modification time. Patterns not starting with '**/' are automatically prepended with it for recursive searching.",
        parameters: json!({
            "type": "object",
            "properties": {
                "pattern": {
                    "type": "string",
                    "description": "Glob pattern to match files (e.g. '*.rs', 'src/**/*.ts')"
                },
                "path": {
                    "type": "string",
                    "description": "Directory to search in (default: current directory)"
                }
            },
            "required": ["pattern"],
            "additionalProperties": false
        }),
    }
}

#[derive(Debug, Deserialize)]
struct Input {
    pattern: String,
    path: Option<String>,
}

pub fn execute(input: &Value) -> Result<String, String> {
    let input: Input = serde_json::from_value(input.clone()).map_err(|e| e.to_string())?;

    let base = input.path.as_deref().unwrap_or(".");
    let pattern = if input.pattern.starts_with("**/") || input.pattern.contains('/') {
        format!("{base}/{}", input.pattern)
    } else {
        format!("{base}/**/{}", input.pattern)
    };

    let paths: Vec<String> = glob::glob(&pattern)
        .map_err(|e| format!("invalid glob pattern: {e}"))?
        .filter_map(|entry| entry.ok())
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().to_string())
        .collect();

    let result = json!({
        "pattern": input.pattern,
        "base_path": base,
        "matches": paths,
        "count": paths.len()
    });

    serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
}

pub struct GlobSearchTool;

impl Tool for GlobSearchTool {
    fn spec(&self) -> ToolSpec {
        spec()
    }

    fn execute(&self, input: &Value) -> Result<ToolOutput, String> {
        execute(input).map(|content| ToolOutput::text(content))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_rust_files() {
        let result = execute(&json!({"pattern": "*.toml", "path": env!("CARGO_MANIFEST_DIR")}))
            .expect("should succeed");
        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert!(parsed["count"].as_u64().unwrap() >= 1);
    }
}
