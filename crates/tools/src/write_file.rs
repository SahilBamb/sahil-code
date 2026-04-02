use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

use crate::{Tool, ToolOutput, ToolSpec};

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: "write_file",
        description: "Write content to a file, creating it and any parent directories if they don't exist. Overwrites the file if it already exists.",
        parameters: json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Absolute or relative path to the file"
                },
                "content": {
                    "type": "string",
                    "description": "The content to write to the file"
                }
            },
            "required": ["path", "content"],
            "additionalProperties": false
        }),
    }
}

#[derive(Debug, Deserialize)]
struct Input {
    path: String,
    content: String,
}

pub fn execute(input: &Value) -> Result<String, String> {
    let input: Input = serde_json::from_value(input.clone()).map_err(|e| e.to_string())?;
    let path = Path::new(&input.path);

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create directories for '{}': {e}", input.path))?;
    }

    let existed = path.exists();
    fs::write(path, &input.content)
        .map_err(|e| format!("failed to write '{}': {e}", input.path))?;

    let result = json!({
        "path": input.path,
        "bytes_written": input.content.len(),
        "created": !existed
    });

    serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
}

pub struct WriteFileTool;

impl Tool for WriteFileTool {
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
    use std::fs;

    #[test]
    fn writes_new_file() {
        let path = std::env::temp_dir().join(format!("claw-write-{}", std::process::id()));
        let _ = fs::remove_file(&path);

        let result = execute(&json!({
            "path": path.to_str().unwrap(),
            "content": "hello world"
        }))
        .expect("should succeed");

        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert_eq!(parsed["created"], true);
        assert_eq!(fs::read_to_string(&path).unwrap(), "hello world");
        fs::remove_file(&path).ok();
    }

    #[test]
    fn overwrites_existing_file() {
        let path = std::env::temp_dir().join(format!("claw-write2-{}", std::process::id()));
        fs::write(&path, "old content").unwrap();

        let result = execute(&json!({
            "path": path.to_str().unwrap(),
            "content": "new content"
        }))
        .expect("should succeed");

        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert_eq!(parsed["created"], false);
        assert_eq!(parsed["bytes_written"], 11);
        assert_eq!(fs::read_to_string(&path).unwrap(), "new content");
        fs::remove_file(&path).ok();
    }

    #[test]
    fn creates_parent_directories() {
        let base = std::env::temp_dir().join(format!("claw-write-nested-{}", std::process::id()));
        let path = base.join("sub").join("dir").join("file.txt");
        let _ = fs::remove_dir_all(&base);

        execute(&json!({
            "path": path.to_str().unwrap(),
            "content": "nested"
        }))
        .expect("should succeed");

        assert_eq!(fs::read_to_string(&path).unwrap(), "nested");
        fs::remove_dir_all(&base).ok();
    }
}
