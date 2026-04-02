use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

// ── Plugin Manifest ─────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManifest {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tools: Vec<PluginToolDecl>,
    #[serde(default)]
    pub hooks: Vec<PluginHookDecl>,
    #[serde(default)]
    pub executable: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginToolDecl {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginHookDecl {
    pub event: String,
    pub handler: String,
}

impl PluginManifest {
    pub fn load(path: &Path) -> Result<Self, String> {
        let content = fs::read_to_string(path)
            .map_err(|e| format!("failed to read plugin manifest: {e}"))?;
        serde_json::from_str(&content)
            .map_err(|e| format!("failed to parse plugin manifest: {e}"))
    }
}

// ── Plugin Loader ───────────────────────────────────────────────────

#[derive(Debug)]
pub struct LoadedPlugin {
    pub manifest: PluginManifest,
    pub dir: PathBuf,
}

impl LoadedPlugin {
    /// Execute a tool declared by this plugin via its executable.
    pub fn execute_tool(&self, tool_name: &str, input: &Value) -> Result<String, String> {
        let exe = self.manifest.executable.as_deref()
            .ok_or_else(|| format!("plugin '{}' has no executable", self.manifest.name))?;

        let exe_path = self.dir.join(exe);
        let input_str = serde_json::to_string(input).unwrap_or_default();

        let output = Command::new(&exe_path)
            .arg("tool")
            .arg(tool_name)
            .arg(&input_str)
            .current_dir(&self.dir)
            .output()
            .map_err(|e| format!("failed to run plugin executable: {e}"))?;

        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).to_string())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).to_string())
        }
    }
}

pub struct PluginLoader;

impl PluginLoader {
    /// Scan a directory for plugin directories containing plugin.json.
    pub fn scan(dir: &Path) -> Vec<LoadedPlugin> {
        let mut plugins = Vec::new();

        let Ok(entries) = fs::read_dir(dir) else {
            return plugins;
        };

        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let manifest_path = path.join("plugin.json");
                if manifest_path.exists() {
                    if let Ok(manifest) = PluginManifest::load(&manifest_path) {
                        plugins.push(LoadedPlugin {
                            manifest,
                            dir: path,
                        });
                    }
                }
            }
        }

        plugins
    }
}

// ── Hook System ─────────────────────────────────────────────────────

pub type HookFn = Box<dyn Fn(&str, &Value) + Send + Sync>;

pub struct HookRegistry {
    hooks: BTreeMap<String, Vec<HookFn>>,
}

impl HookRegistry {
    pub fn new() -> Self {
        Self {
            hooks: BTreeMap::new(),
        }
    }

    pub fn register(&mut self, event: &str, handler: HookFn) {
        self.hooks
            .entry(event.to_string())
            .or_default()
            .push(handler);
    }

    pub fn fire(&self, event: &str, data: &Value) {
        if let Some(handlers) = self.hooks.get(event) {
            for handler in handlers {
                handler(event, data);
            }
        }
    }

    pub fn events(&self) -> Vec<&String> {
        self.hooks.keys().collect()
    }
}

impl Default for HookRegistry {
    fn default() -> Self {
        Self::new()
    }
}

// ── MCP Client (simplified) ────────────────────────────────────────

/// Minimal MCP (Model Context Protocol) client that communicates with
/// external tool servers via stdin/stdout JSON-RPC.
#[derive(Debug)]
pub struct McpClient {
    server_command: String,
    server_args: Vec<String>,
}

impl McpClient {
    pub fn new(command: impl Into<String>, args: Vec<String>) -> Self {
        Self {
            server_command: command.into(),
            server_args: args,
        }
    }

    /// List tools available from the MCP server.
    pub fn list_tools(&self) -> Result<Vec<McpToolInfo>, String> {
        let request = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/list",
            "params": {}
        });

        let response = self.call(&request)?;

        let tools = response
            .get("result")
            .and_then(|r| r.get("tools"))
            .and_then(|t| t.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| {
                        Some(McpToolInfo {
                            name: t.get("name")?.as_str()?.to_string(),
                            description: t.get("description").and_then(|d| d.as_str()).unwrap_or("").to_string(),
                            input_schema: t.get("inputSchema").cloned().unwrap_or(Value::Null),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        Ok(tools)
    }

    /// Call a tool on the MCP server.
    pub fn call_tool(&self, name: &str, arguments: &Value) -> Result<String, String> {
        let request = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": name,
                "arguments": arguments
            }
        });

        let response = self.call(&request)?;

        response
            .get("result")
            .and_then(|r| r.get("content"))
            .and_then(|c| c.as_array())
            .and_then(|arr| arr.first())
            .and_then(|item| item.get("text"))
            .and_then(|t| t.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| "MCP server returned no content".to_string())
    }

    fn call(&self, request: &Value) -> Result<Value, String> {
        let input = serde_json::to_string(request).unwrap();

        let output = Command::new(&self.server_command)
            .args(&self.server_args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .and_then(|mut child| {
                if let Some(mut stdin) = child.stdin.take() {
                    use std::io::Write;
                    let _ = write!(stdin, "{input}\n");
                }
                child.wait_with_output()
            })
            .map_err(|e| format!("MCP server error: {e}"))?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        serde_json::from_str(stdout.trim())
            .map_err(|e| format!("failed to parse MCP response: {e}"))
    }
}

#[derive(Debug, Clone)]
pub struct McpToolInfo {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

// ── Bundled Skills ──────────────────────────────────────────────────

/// Higher-level capabilities built on top of tools.
pub struct SkillDefinition {
    pub name: &'static str,
    pub description: &'static str,
    pub system_prompt_addition: &'static str,
}

pub fn bundled_skills() -> Vec<SkillDefinition> {
    vec![
        SkillDefinition {
            name: "verify",
            description: "Run project tests and type-checks after making changes",
            system_prompt_addition: "After making code changes, always run the project's test suite using the bash tool. Report test results faithfully.",
        },
        SkillDefinition {
            name: "commit",
            description: "Stage and commit changes with a descriptive message",
            system_prompt_addition: "When asked to commit, use git add and git commit with a concise conventional commit message. Never force push.",
        },
        SkillDefinition {
            name: "refactor",
            description: "Restructure code while preserving behavior",
            system_prompt_addition: "When refactoring, make small incremental changes. Run tests after each change. Do not change behavior unless explicitly asked.",
        },
        SkillDefinition {
            name: "explain",
            description: "Explain code structure and logic in detail",
            system_prompt_addition: "When explaining code, read the relevant files first. Provide clear explanations with references to specific line numbers and functions.",
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_roundtrip() {
        let manifest = PluginManifest {
            name: "test-plugin".into(),
            version: "0.1.0".into(),
            description: "A test plugin".into(),
            tools: vec![PluginToolDecl {
                name: "greet".into(),
                description: "Say hello".into(),
                parameters: serde_json::json!({"type": "object"}),
            }],
            hooks: vec![PluginHookDecl {
                event: "tool:before".into(),
                handler: "on_before".into(),
            }],
            executable: Some("run.sh".into()),
        };

        let json = serde_json::to_string_pretty(&manifest).unwrap();
        let restored: PluginManifest = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.name, "test-plugin");
        assert_eq!(restored.tools.len(), 1);
        assert_eq!(restored.hooks.len(), 1);
    }

    #[test]
    fn manifest_load_from_file() {
        let dir = std::env::temp_dir().join(format!("claw-plugin-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let manifest_path = dir.join("plugin.json");
        fs::write(
            &manifest_path,
            r#"{"name": "test", "version": "1.0", "tools": []}"#,
        )
        .unwrap();

        let manifest = PluginManifest::load(&manifest_path).unwrap();
        assert_eq!(manifest.name, "test");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn plugin_loader_scans_directory() {
        let base = std::env::temp_dir().join(format!("claw-plugins-{}", std::process::id()));
        let plugin_dir = base.join("my-plugin");
        fs::create_dir_all(&plugin_dir).unwrap();
        fs::write(
            plugin_dir.join("plugin.json"),
            r#"{"name": "my-plugin", "version": "0.1.0"}"#,
        )
        .unwrap();

        let plugins = PluginLoader::scan(&base);
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].manifest.name, "my-plugin");

        fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn hook_registry_fires() {
        use std::sync::{Arc, Mutex};

        let fired = Arc::new(Mutex::new(Vec::new()));
        let fired_clone = fired.clone();

        let mut registry = HookRegistry::new();
        registry.register(
            "tool:before",
            Box::new(move |event, _data| {
                fired_clone.lock().unwrap().push(event.to_string());
            }),
        );

        registry.fire("tool:before", &serde_json::json!({"tool": "bash"}));
        assert_eq!(fired.lock().unwrap().len(), 1);

        registry.fire("tool:after", &serde_json::json!({}));
        assert_eq!(fired.lock().unwrap().len(), 1);
    }

    #[test]
    fn bundled_skills_exist() {
        let skills = bundled_skills();
        assert!(skills.len() >= 4);
        assert!(skills.iter().any(|s| s.name == "verify"));
        assert!(skills.iter().any(|s| s.name == "commit"));
    }
}
