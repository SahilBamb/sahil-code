use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;

use crate::{Tool, ToolOutput, ToolSpec};

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: "read_file",
        description: "Read a text file from the filesystem. Returns the file contents with line numbers. Supports optional offset and limit for reading portions of large files.",
        parameters: json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Absolute or relative path to the file"
                },
                "offset": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Line number to start reading from (0-based)"
                },
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "Maximum number of lines to read"
                }
            },
            "required": ["path"],
            "additionalProperties": false
        }),
    }
}

#[derive(Debug, Deserialize)]
struct Input {
    path: String,
    offset: Option<usize>,
    limit: Option<usize>,
}

pub fn execute(input: &Value) -> Result<String, String> {
    let input: Input = serde_json::from_value(input.clone()).map_err(|e| e.to_string())?;

    let content = fs::read_to_string(&input.path)
        .map_err(|e| format!("failed to read '{}': {e}", input.path))?;

    let lines: Vec<&str> = content.lines().collect();
    let total_lines = lines.len();
    let offset = input.offset.unwrap_or(0);
    let limit = input.limit.unwrap_or(lines.len().saturating_sub(offset));

    let selected: Vec<String> = lines
        .iter()
        .enumerate()
        .skip(offset)
        .take(limit)
        .map(|(i, line)| format!("{:>6}|{line}", i + 1))
        .collect();

    let result = json!({
        "path": input.path,
        "total_lines": total_lines,
        "offset": offset,
        "lines_returned": selected.len(),
        "content": selected.join("\n")
    });

    serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
}

pub struct ReadFileTool;

impl Tool for ReadFileTool {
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

    fn write_temp(name: &str, content: &str) -> String {
        let path = std::env::temp_dir().join(format!("claw-{name}-{}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        path.to_string_lossy().to_string()
    }

    #[test]
    fn reads_entire_file() {
        let path = write_temp("read1", "line1\nline2\nline3");
        let result = execute(&json!({"path": path})).expect("should succeed");
        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert_eq!(parsed["total_lines"], 3);
        assert_eq!(parsed["lines_returned"], 3);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn reads_with_offset_and_limit() {
        let path = write_temp("read2", "a\nb\nc\nd\ne");
        let result = execute(&json!({"path": path, "offset": 1, "limit": 2})).expect("ok");
        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert_eq!(parsed["lines_returned"], 2);
        let content = parsed["content"].as_str().unwrap();
        assert!(content.contains("b"));
        assert!(content.contains("c"));
        std::fs::remove_file(&path).ok();
    }
}
