use serde::Deserialize;
use serde_json::{json, Value};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::{Tool, ToolOutput, ToolSpec};

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: "bash",
        description: "Execute a shell command in the current workspace. Use for running tests, installing packages, exploring the filesystem, or any other terminal operation.",
        parameters: json!({
            "type": "object",
            "properties": {
                "command": {
                    "type": "string",
                    "description": "The shell command to execute"
                },
                "timeout": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "Timeout in seconds (default: 30)"
                },
                "run_in_background": {
                    "type": "boolean",
                    "description": "If true, spawn the command and return immediately with its PID"
                }
            },
            "required": ["command"],
            "additionalProperties": false
        }),
    }
}

#[derive(Debug, Deserialize)]
struct Input {
    command: String,
    timeout: Option<u64>,
    run_in_background: Option<bool>,
}

pub fn execute(input: &Value) -> Result<String, String> {
    let input: Input = serde_json::from_value(input.clone()).map_err(|e| e.to_string())?;

    if input.run_in_background.unwrap_or(false) {
        return execute_background(&input.command);
    }

    let timeout = Duration::from_secs(input.timeout.unwrap_or(30));
    let start = Instant::now();

    let mut child = Command::new("sh")
        .arg("-lc")
        .arg(&input.command)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to spawn shell: {e}"))?;

    if poll_until_done(&mut child, timeout) {
        let elapsed_ms = start.elapsed().as_millis() as u64;
        let output = child
            .wait_with_output()
            .map_err(|e| format!("failed to collect output: {e}"))?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let exit_code = output.status.code().unwrap_or(-1);

        let result = json!({
            "stdout": stdout.as_ref(),
            "stderr": stderr.as_ref(),
            "exit_code": exit_code,
            "interrupted": false,
            "duration_ms": elapsed_ms,
        });
        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
    } else {
        let elapsed_ms = start.elapsed().as_millis() as u64;
        let _ = child.kill();
        let _ = child.wait();

        let result = json!({
            "stdout": "",
            "stderr": format!("Command timed out after {}s", timeout.as_secs()),
            "exit_code": -1,
            "interrupted": true,
            "duration_ms": elapsed_ms,
        });
        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
    }
}

/// Polls child until it exits or timeout is reached. Returns true if exited.
fn poll_until_done(child: &mut Child, timeout: Duration) -> bool {
    let start = Instant::now();
    let poll_interval = Duration::from_millis(50);

    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    return false;
                }
                std::thread::sleep(poll_interval);
            }
            Err(_) => return false,
        }
    }
}

fn execute_background(command: &str) -> Result<String, String> {
    let child = Command::new("sh")
        .arg("-lc")
        .arg(command)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to spawn background shell: {e}"))?;

    let pid = child.id();
    let result = json!({
        "background_pid": pid,
        "command": command,
    });
    serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
}

pub struct BashTool;

impl Tool for BashTool {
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
    fn runs_simple_command() {
        let result = execute(&json!({"command": "echo hello"})).expect("should succeed");
        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert_eq!(parsed["exit_code"], 0);
        assert_eq!(parsed["interrupted"], false);
        assert!(parsed["stdout"].as_str().unwrap().contains("hello"));
        assert!(parsed["duration_ms"].as_u64().is_some());
    }

    #[test]
    fn captures_exit_code() {
        let result = execute(&json!({"command": "exit 42"})).expect("should succeed");
        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert_eq!(parsed["exit_code"], 42);
    }

    #[test]
    fn enforces_timeout() {
        let result = execute(&json!({"command": "sleep 10", "timeout": 1})).expect("should succeed");
        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert_eq!(parsed["interrupted"], true);
    }

    #[test]
    fn runs_background_command() {
        let result = execute(&json!({"command": "sleep 0.1", "run_in_background": true}))
            .expect("should succeed");
        let parsed: Value = serde_json::from_str(&result).expect("valid json");
        assert!(parsed["background_pid"].as_u64().is_some());
    }
}
