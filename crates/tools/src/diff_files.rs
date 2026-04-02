use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;

use crate::{Tool, ToolOutput, ToolSpec};

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: "diff_files",
        description: "Compare two files and produce a unified diff. Useful for reviewing changes between an original and modified file.",
        parameters: json!({
            "type": "object",
            "properties": {
                "file_a": {
                    "type": "string",
                    "description": "Path to the first (original) file"
                },
                "file_b": {
                    "type": "string",
                    "description": "Path to the second (modified) file"
                },
                "context_lines": {
                    "type": "integer",
                    "minimum": 0,
                    "description": "Number of context lines around each change (default: 3)"
                }
            },
            "required": ["file_a", "file_b"],
            "additionalProperties": false
        }),
    }
}

#[derive(Debug, Deserialize)]
struct Input {
    file_a: String,
    file_b: String,
    context_lines: Option<usize>,
}

pub fn execute(input: &Value) -> Result<String, String> {
    let input: Input = serde_json::from_value(input.clone()).map_err(|e| e.to_string())?;

    let content_a =
        fs::read_to_string(&input.file_a).map_err(|e| format!("failed to read '{}': {e}", input.file_a))?;
    let content_b =
        fs::read_to_string(&input.file_b).map_err(|e| format!("failed to read '{}': {e}", input.file_b))?;

    let context = input.context_lines.unwrap_or(3);

    let lines_a: Vec<&str> = content_a.lines().collect();
    let lines_b: Vec<&str> = content_b.lines().collect();

    let diff = unified_diff(&lines_a, &lines_b, &input.file_a, &input.file_b, context);

    let identical = lines_a == lines_b;

    let result = json!({
        "file_a": input.file_a,
        "file_b": input.file_b,
        "identical": identical,
        "diff": diff
    });

    serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
}

fn unified_diff(
    lines_a: &[&str],
    lines_b: &[&str],
    name_a: &str,
    name_b: &str,
    context: usize,
) -> String {
    let lcs = lcs_table(lines_a, lines_b);
    let mut edits = Vec::new();
    backtrack(&lcs, lines_a, lines_b, lines_a.len(), lines_b.len(), &mut edits);
    edits.reverse();

    if edits.iter().all(|e| matches!(e, Edit::Equal(_))) {
        return String::new();
    }

    let mut output = String::new();
    output.push_str(&format!("--- {name_a}\n"));
    output.push_str(&format!("+++ {name_b}\n"));

    let hunks = build_hunks(&edits, context);
    for hunk in hunks {
        output.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            hunk.old_start + 1,
            hunk.old_len,
            hunk.new_start + 1,
            hunk.new_len
        ));
        for line in &hunk.lines {
            output.push_str(line);
            output.push('\n');
        }
    }

    output
}

#[derive(Debug)]
enum Edit<'a> {
    Equal(&'a str),
    Delete(&'a str),
    Insert(&'a str),
}

fn lcs_table(a: &[&str], b: &[&str]) -> Vec<Vec<usize>> {
    let m = a.len();
    let n = b.len();
    let mut dp = vec![vec![0usize; n + 1]; m + 1];
    for i in 1..=m {
        for j in 1..=n {
            dp[i][j] = if a[i - 1] == b[j - 1] {
                dp[i - 1][j - 1] + 1
            } else {
                dp[i - 1][j].max(dp[i][j - 1])
            };
        }
    }
    dp
}

fn backtrack<'a>(
    dp: &[Vec<usize>],
    a: &[&'a str],
    b: &[&'a str],
    i: usize,
    j: usize,
    edits: &mut Vec<Edit<'a>>,
) {
    if i == 0 && j == 0 {
        return;
    }
    if i > 0 && j > 0 && a[i - 1] == b[j - 1] {
        backtrack(dp, a, b, i - 1, j - 1, edits);
        edits.push(Edit::Equal(a[i - 1]));
    } else if j > 0 && (i == 0 || dp[i][j - 1] >= dp[i - 1][j]) {
        backtrack(dp, a, b, i, j - 1, edits);
        edits.push(Edit::Insert(b[j - 1]));
    } else if i > 0 {
        backtrack(dp, a, b, i - 1, j, edits);
        edits.push(Edit::Delete(a[i - 1]));
    }
}

struct Hunk {
    old_start: usize,
    old_len: usize,
    new_start: usize,
    new_len: usize,
    lines: Vec<String>,
}

fn build_hunks(edits: &[Edit], context: usize) -> Vec<Hunk> {
    let mut hunks = Vec::new();
    let mut old_idx = 0usize;
    let mut new_idx = 0usize;

    let mut change_ranges: Vec<(usize, usize)> = Vec::new();
    let mut idx = 0;
    for (i, edit) in edits.iter().enumerate() {
        match edit {
            Edit::Equal(_) => idx += 1,
            _ => {
                let start = i.saturating_sub(context);
                let end = (i + context + 1).min(edits.len());
                if let Some(last) = change_ranges.last_mut() {
                    if start <= last.1 {
                        last.1 = end;
                    } else {
                        change_ranges.push((start, end));
                    }
                } else {
                    change_ranges.push((start, end));
                }
                idx += 1;
            }
        }
        let _ = idx;
    }

    for (range_start, range_end) in change_ranges {
        let mut hunk_lines = Vec::new();
        let mut h_old = 0;
        let mut h_new = 0;

        let mut o = 0;
        let mut n = 0;
        for (i, edit) in edits.iter().enumerate() {
            if i >= range_start && i < range_end {
                if h_old == 0 && h_new == 0 {
                    old_idx = o;
                    new_idx = n;
                }
                match edit {
                    Edit::Equal(s) => {
                        hunk_lines.push(format!(" {s}"));
                        h_old += 1;
                        h_new += 1;
                    }
                    Edit::Delete(s) => {
                        hunk_lines.push(format!("-{s}"));
                        h_old += 1;
                    }
                    Edit::Insert(s) => {
                        hunk_lines.push(format!("+{s}"));
                        h_new += 1;
                    }
                }
            }
            match edit {
                Edit::Equal(_) => { o += 1; n += 1; }
                Edit::Delete(_) => { o += 1; }
                Edit::Insert(_) => { n += 1; }
            }
        }

        hunks.push(Hunk {
            old_start: old_idx,
            old_len: h_old,
            new_start: new_idx,
            new_len: h_new,
            lines: hunk_lines,
        });
    }

    hunks
}

pub struct DiffFilesTool;

impl Tool for DiffFilesTool {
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

    fn write_temp(name: &str, content: &str) -> String {
        let path = std::env::temp_dir().join(format!("claw-diff-{name}-{}", std::process::id()));
        fs::write(&path, content).unwrap();
        path.to_string_lossy().to_string()
    }

    #[test]
    fn identical_files() {
        let a = write_temp("ident_a", "line1\nline2\n");
        let b = write_temp("ident_b", "line1\nline2\n");

        let result = execute(&json!({"file_a": a, "file_b": b})).expect("should succeed");
        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert_eq!(parsed["identical"], true);

        fs::remove_file(&a).ok();
        fs::remove_file(&b).ok();
    }

    #[test]
    fn different_files() {
        let a = write_temp("diff_a", "line1\nline2\nline3\n");
        let b = write_temp("diff_b", "line1\nmodified\nline3\n");

        let result = execute(&json!({"file_a": a, "file_b": b})).expect("should succeed");
        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert_eq!(parsed["identical"], false);
        let diff = parsed["diff"].as_str().unwrap();
        assert!(diff.contains("-line2"));
        assert!(diff.contains("+modified"));

        fs::remove_file(&a).ok();
        fs::remove_file(&b).ok();
    }

    #[test]
    fn missing_file_errors() {
        let a = write_temp("missing_a", "content");
        let err = execute(&json!({
            "file_a": a,
            "file_b": "/tmp/claw-nonexistent-99999"
        }))
        .expect_err("should fail");
        assert!(err.contains("failed to read"));
        fs::remove_file(&a).ok();
    }
}
