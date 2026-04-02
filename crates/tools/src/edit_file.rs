use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;

use crate::{Tool, ToolOutput, ToolSpec};

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: "edit_file",
        description: "Replace occurrences of a string in a file. The old_string must match exactly (including whitespace and indentation). Use replace_all to replace all occurrences.",
        parameters: json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Path to the file to edit"
                },
                "old_string": {
                    "type": "string",
                    "description": "The exact string to find and replace"
                },
                "new_string": {
                    "type": "string",
                    "description": "The string to replace it with"
                },
                "replace_all": {
                    "type": "boolean",
                    "description": "If true, replace all occurrences (default: false)"
                }
            },
            "required": ["path", "old_string", "new_string"],
            "additionalProperties": false
        }),
    }
}

#[derive(Debug, Deserialize)]
struct Input {
    path: String,
    old_string: String,
    new_string: String,
    replace_all: Option<bool>,
}

pub fn execute(input: &Value) -> Result<String, String> {
    let input: Input = serde_json::from_value(input.clone()).map_err(|e| e.to_string())?;

    let content = fs::read_to_string(&input.path)
        .map_err(|e| format!("failed to read '{}': {e}", input.path))?;

    let occurrences = content.matches(&input.old_string).count();
    if occurrences == 0 {
        return Err(format!(
            "old_string not found in '{}'. Make sure it matches exactly.",
            input.path
        ));
    }

    let replace_all = input.replace_all.unwrap_or(false);
    if !replace_all && occurrences > 1 {
        return Err(format!(
            "old_string has {occurrences} occurrences in '{}'. Use replace_all or provide more context to make it unique.",
            input.path
        ));
    }

    let new_content = if replace_all {
        content.replace(&input.old_string, &input.new_string)
    } else {
        content.replacen(&input.old_string, &input.new_string, 1)
    };

    fs::write(&input.path, &new_content)
        .map_err(|e| format!("failed to write '{}': {e}", input.path))?;

    let result = json!({
        "path": input.path,
        "replacements": if replace_all { occurrences } else { 1 }
    });

    serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
}

pub struct EditFileTool;

impl Tool for EditFileTool {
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
    fn replaces_single_occurrence() {
        let path = std::env::temp_dir().join(format!("claw-edit-{}", std::process::id()));
        fs::write(&path, "hello world").unwrap();

        let result = execute(&json!({
            "path": path.to_str().unwrap(),
            "old_string": "world",
            "new_string": "rust"
        }))
        .expect("should succeed");

        assert_eq!(fs::read_to_string(&path).unwrap(), "hello rust");
        let parsed: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["replacements"], 1);
        fs::remove_file(&path).ok();
    }

    #[test]
    fn rejects_ambiguous_match() {
        let path = std::env::temp_dir().join(format!("claw-edit2-{}", std::process::id()));
        fs::write(&path, "aaa").unwrap();

        let err = execute(&json!({
            "path": path.to_str().unwrap(),
            "old_string": "a",
            "new_string": "b"
        }))
        .expect_err("should fail");

        assert!(err.contains("occurrences"));
        fs::remove_file(&path).ok();
    }

    #[test]
    fn replace_all_replaces_every_occurrence() {
        let path = std::env::temp_dir().join(format!("claw-edit3-{}", std::process::id()));
        fs::write(&path, "foo bar foo baz foo").unwrap();

        let result = execute(&json!({
            "path": path.to_str().unwrap(),
            "old_string": "foo",
            "new_string": "qux",
            "replace_all": true
        }))
        .expect("should succeed");

        assert_eq!(fs::read_to_string(&path).unwrap(), "qux bar qux baz qux");
        let parsed: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["replacements"], 3);
        fs::remove_file(&path).ok();
    }

    #[test]
    fn errors_when_old_string_not_found() {
        let path = std::env::temp_dir().join(format!("claw-edit4-{}", std::process::id()));
        fs::write(&path, "hello world").unwrap();

        let err = execute(&json!({
            "path": path.to_str().unwrap(),
            "old_string": "xyz",
            "new_string": "abc"
        }))
        .expect_err("should fail");

        assert!(err.contains("not found"));
        fs::remove_file(&path).ok();
    }

    #[test]
    fn errors_on_missing_file() {
        let err = execute(&json!({
            "path": "/tmp/claw-nonexistent-file-12345",
            "old_string": "a",
            "new_string": "b"
        }))
        .expect_err("should fail");

        assert!(err.contains("failed to read"));
    }
}
