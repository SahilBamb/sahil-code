use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

use crate::{Tool, ToolOutput, ToolSpec};

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: "list_directory",
        description: "List the contents of a directory. Returns file names, sizes, and types (file/directory). Useful for exploring project structure.",
        parameters: json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Directory path to list (default: current directory)"
                },
                "recursive": {
                    "type": "boolean",
                    "description": "If true, list recursively up to max_depth (default: false)"
                },
                "max_depth": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "Maximum recursion depth (default: 3)"
                }
            },
            "additionalProperties": false
        }),
    }
}

#[derive(Debug, Deserialize)]
struct Input {
    path: Option<String>,
    recursive: Option<bool>,
    max_depth: Option<usize>,
}

#[derive(Debug, serde::Serialize)]
struct Entry {
    name: String,
    #[serde(rename = "type")]
    entry_type: &'static str,
    size: Option<u64>,
}

pub fn execute(input: &Value) -> Result<String, String> {
    let input: Input = serde_json::from_value(input.clone()).map_err(|e| e.to_string())?;

    let dir = input.path.as_deref().unwrap_or(".");
    let path = Path::new(dir);

    if !path.is_dir() {
        return Err(format!("'{}' is not a directory", dir));
    }

    let recursive = input.recursive.unwrap_or(false);
    let max_depth = input.max_depth.unwrap_or(3);

    let mut entries = Vec::new();
    list_dir(path, &mut entries, recursive, max_depth, 0)?;

    let result = json!({
        "path": dir,
        "entries": entries,
        "count": entries.len()
    });

    serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
}

fn list_dir(
    path: &Path,
    entries: &mut Vec<Entry>,
    recursive: bool,
    max_depth: usize,
    current_depth: usize,
) -> Result<(), String> {
    let read_dir = fs::read_dir(path).map_err(|e| format!("failed to read '{}': {e}", path.display()))?;

    let mut dir_entries: Vec<_> = read_dir.flatten().collect();
    dir_entries.sort_by_key(|e| e.file_name());

    for entry in dir_entries {
        let meta = entry.metadata().ok();
        let is_dir = meta.as_ref().map_or(false, |m| m.is_dir());
        let name = if current_depth > 0 {
            entry.path().to_string_lossy().to_string()
        } else {
            entry.file_name().to_string_lossy().to_string()
        };

        // Skip hidden dirs like .git for recursive listings
        if is_dir && recursive && entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }

        entries.push(Entry {
            name,
            entry_type: if is_dir { "directory" } else { "file" },
            size: if is_dir { None } else { meta.map(|m| m.len()) },
        });

        if is_dir && recursive && current_depth < max_depth {
            list_dir(&entry.path(), entries, recursive, max_depth, current_depth + 1)?;
        }
    }

    Ok(())
}

pub struct ListDirectoryTool;

impl Tool for ListDirectoryTool {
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
    fn lists_current_directory() {
        let result = execute(&json!({})).expect("should succeed");
        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert!(parsed["count"].as_u64().unwrap() >= 1);
    }

    #[test]
    fn lists_specific_directory() {
        let result = execute(&json!({"path": env!("CARGO_MANIFEST_DIR")}))
            .expect("should succeed");
        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert!(parsed["count"].as_u64().unwrap() >= 1);
    }

    #[test]
    fn errors_on_nonexistent_dir() {
        let err = execute(&json!({"path": "/tmp/claw-nonexistent-dir-12345"}))
            .expect_err("should fail");
        assert!(err.contains("not a directory"));
    }

    #[test]
    fn recursive_listing() {
        let base = std::env::temp_dir().join(format!("claw-listdir-{}", std::process::id()));
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("file.txt"), "x").unwrap();
        std::fs::write(base.join("sub").join("nested.txt"), "y").unwrap();

        let result = execute(&json!({
            "path": base.to_str().unwrap(),
            "recursive": true
        }))
        .expect("should succeed");
        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert!(parsed["count"].as_u64().unwrap() >= 3);

        std::fs::remove_dir_all(&base).ok();
    }
}
