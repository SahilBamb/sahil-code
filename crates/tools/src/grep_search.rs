use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

use crate::{Tool, ToolOutput, ToolSpec};

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: "grep_search",
        description: "Search file contents using a regex pattern. Returns matching lines with file paths and line numbers. Searches recursively from the given path.",
        parameters: json!({
            "type": "object",
            "properties": {
                "pattern": {
                    "type": "string",
                    "description": "Regex pattern to search for"
                },
                "path": {
                    "type": "string",
                    "description": "File or directory to search in (default: current directory)"
                },
                "glob": {
                    "type": "string",
                    "description": "Glob pattern to filter files (e.g. '*.rs')"
                },
                "case_insensitive": {
                    "type": "boolean",
                    "description": "Case insensitive search (default: false)"
                },
                "context_lines": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Lines of context before and after each match"
                },
                "max_results": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "Maximum number of matches to return (default: 100)"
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
    glob: Option<String>,
    case_insensitive: Option<bool>,
    context_lines: Option<usize>,
    max_results: Option<usize>,
}

#[derive(Debug, serde::Serialize)]
struct MatchResult {
    file: String,
    line: usize,
    content: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    context_before: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    context_after: Vec<String>,
}

pub fn execute(input: &Value) -> Result<String, String> {
    let input: Input = serde_json::from_value(input.clone()).map_err(|e| e.to_string())?;

    let pattern_str = if input.case_insensitive.unwrap_or(false) {
        format!("(?i){}", input.pattern)
    } else {
        input.pattern.clone()
    };
    let re = Regex::new(&pattern_str).map_err(|e| format!("invalid regex: {e}"))?;

    let base = input.path.as_deref().unwrap_or(".");
    let base_path = Path::new(base);
    let max_results = input.max_results.unwrap_or(100);
    let context = input.context_lines.unwrap_or(0);

    let mut matches = Vec::new();

    if base_path.is_file() {
        search_file(base_path, &re, context, &mut matches, max_results);
    } else {
        let glob_pattern = match &input.glob {
            Some(g) => format!("{base}/**/{g}"),
            None => format!("{base}/**/*"),
        };
        if let Ok(entries) = glob::glob(&glob_pattern) {
            for entry in entries.flatten() {
                if entry.is_file() && matches.len() < max_results {
                    search_file(&entry, &re, context, &mut matches, max_results);
                }
            }
        }
    }

    let result = json!({
        "pattern": input.pattern,
        "matches": matches,
        "count": matches.len(),
        "truncated": matches.len() >= max_results
    });

    serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
}

fn search_file(
    path: &Path,
    re: &Regex,
    context: usize,
    matches: &mut Vec<MatchResult>,
    max: usize,
) {
    let Ok(content) = fs::read_to_string(path) else {
        return;
    };
    let lines: Vec<&str> = content.lines().collect();
    let file_path = path.to_string_lossy().to_string();

    for (i, line) in lines.iter().enumerate() {
        if matches.len() >= max {
            return;
        }
        if re.is_match(line) {
            let context_before: Vec<String> = if context > 0 {
                let start = i.saturating_sub(context);
                lines[start..i].iter().map(|s| s.to_string()).collect()
            } else {
                Vec::new()
            };

            let context_after: Vec<String> = if context > 0 {
                let end = (i + 1 + context).min(lines.len());
                lines[i + 1..end].iter().map(|s| s.to_string()).collect()
            } else {
                Vec::new()
            };

            matches.push(MatchResult {
                file: file_path.clone(),
                line: i + 1,
                content: line.to_string(),
                context_before,
                context_after,
            });
        }
    }
}

pub struct GrepSearchTool;

impl Tool for GrepSearchTool {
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
    fn searches_in_directory() {
        let result = execute(&json!({
            "pattern": "fn spec",
            "path": concat!(env!("CARGO_MANIFEST_DIR"), "/src"),
            "glob": "*.rs"
        }))
        .expect("should succeed");
        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert!(parsed["count"].as_u64().unwrap() >= 1);
    }

    #[test]
    fn case_insensitive_search() {
        let dir = std::env::temp_dir().join(format!("claw-grep-ci-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("test.txt"), "Hello World\nhello world\nHELLO WORLD").unwrap();

        let result = execute(&json!({
            "pattern": "hello",
            "path": dir.to_str().unwrap(),
            "case_insensitive": true
        }))
        .expect("should succeed");
        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert_eq!(parsed["count"], 3);

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn includes_context_lines() {
        let dir = std::env::temp_dir().join(format!("claw-grep-ctx-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("test.txt"),
            "line1\nline2\nMATCH\nline4\nline5",
        )
        .unwrap();

        let result = execute(&json!({
            "pattern": "MATCH",
            "path": dir.to_str().unwrap(),
            "context_lines": 1
        }))
        .expect("should succeed");
        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        let first = &parsed["matches"][0];
        assert_eq!(first["line"], 3);
        assert_eq!(first["context_before"][0], "line2");
        assert_eq!(first["context_after"][0], "line4");

        fs::remove_dir_all(&dir).ok();
    }
}
