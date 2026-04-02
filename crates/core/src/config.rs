use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

/// Layered configuration with user, project, and local overrides.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClawConfig {
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    #[serde(default)]
    pub permission_mode: Option<String>,
    #[serde(default)]
    pub max_iterations: Option<usize>,
    #[serde(default)]
    pub compaction_threshold: Option<usize>,
    #[serde(default)]
    pub extra: Option<Value>,
}

impl ClawConfig {
    /// Deep-merge `other` onto `self`. Fields in `other` override `self` when present.
    pub fn merge(mut self, other: ClawConfig) -> Self {
        if other.provider.is_some() {
            self.provider = other.provider;
        }
        if other.model.is_some() {
            self.model = other.model;
        }
        if other.base_url.is_some() {
            self.base_url = other.base_url;
        }
        if other.max_tokens.is_some() {
            self.max_tokens = other.max_tokens;
        }
        if other.permission_mode.is_some() {
            self.permission_mode = other.permission_mode;
        }
        if other.max_iterations.is_some() {
            self.max_iterations = other.max_iterations;
        }
        if other.compaction_threshold.is_some() {
            self.compaction_threshold = other.compaction_threshold;
        }
        if other.extra.is_some() {
            self.extra = other.extra;
        }
        self
    }

    pub fn load_from_path(path: impl AsRef<Path>) -> Option<Self> {
        let content = fs::read_to_string(path.as_ref()).ok()?;
        serde_json::from_str(&content).ok()
    }
}

/// Load the fully-merged config from user + project + local layers.
pub fn load_layered_config(project_root: Option<&Path>) -> ClawConfig {
    let mut config = ClawConfig::default();

    // Layer 1: User-level (~/.claw/config.json)
    if let Some(home) = home_dir() {
        let user_path = home.join(".claw").join("config.json");
        if let Some(user_config) = ClawConfig::load_from_path(&user_path) {
            config = config.merge(user_config);
        }
    }

    // Layer 2: Project-level (.claw/config.json in project root)
    if let Some(root) = project_root {
        let project_path = root.join(".claw").join("config.json");
        if let Some(project_config) = ClawConfig::load_from_path(&project_path) {
            config = config.merge(project_config);
        }
    }

    // Layer 3: Local-level (.claw/config.local.json in project root)
    if let Some(root) = project_root {
        let local_path = root.join(".claw").join("config.local.json");
        if let Some(local_config) = ClawConfig::load_from_path(&local_path) {
            config = config.merge(local_config);
        }
    }

    config
}

fn home_dir() -> Option<PathBuf> {
    std::env::var("HOME").ok().map(PathBuf::from)
}

/// Discover project instruction files from ancestor directories.
pub fn discover_instructions(start: &Path) -> Vec<String> {
    let candidates = [
        "AGENTS.md",
        "CLAUDE.md",
        ".claw/instructions.md",
        ".github/copilot-instructions.md",
    ];

    let mut instructions = Vec::new();
    let mut current = start.to_path_buf();

    loop {
        for candidate in &candidates {
            let path = current.join(candidate);
            if path.is_file() {
                if let Ok(content) = fs::read_to_string(&path) {
                    instructions.push(content);
                }
            }
        }
        if !current.pop() {
            break;
        }
    }

    instructions.reverse();
    instructions
}

/// Inject git context (status + diff stat) into the system prompt.
pub fn git_context(cwd: &Path) -> Option<String> {
    let status = std::process::Command::new("git")
        .arg("status")
        .arg("--short")
        .current_dir(cwd)
        .output()
        .ok()?;

    if !status.status.success() {
        return None;
    }

    let status_text = String::from_utf8_lossy(&status.stdout);

    let diff = std::process::Command::new("git")
        .arg("diff")
        .arg("--stat")
        .current_dir(cwd)
        .output()
        .ok()?;

    let diff_text = String::from_utf8_lossy(&diff.stdout);

    if status_text.is_empty() && diff_text.is_empty() {
        return None;
    }

    let mut context = String::from("# Git Context\n");
    if !status_text.is_empty() {
        context.push_str("## git status --short\n```\n");
        context.push_str(&status_text);
        context.push_str("```\n");
    }
    if !diff_text.is_empty() {
        context.push_str("## git diff --stat\n```\n");
        context.push_str(&diff_text);
        context.push_str("```\n");
    }

    Some(context)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_overrides_fields() {
        let base = ClawConfig {
            model: Some("gpt-4".into()),
            max_tokens: Some(1000),
            ..Default::default()
        };
        let overlay = ClawConfig {
            model: Some("claude-3".into()),
            provider: Some("anthropic".into()),
            ..Default::default()
        };
        let merged = base.merge(overlay);
        assert_eq!(merged.model.as_deref(), Some("claude-3"));
        assert_eq!(merged.max_tokens, Some(1000));
        assert_eq!(merged.provider.as_deref(), Some("anthropic"));
    }

    #[test]
    fn merge_preserves_base_when_overlay_empty() {
        let base = ClawConfig {
            model: Some("gpt-4".into()),
            permission_mode: Some("prompt".into()),
            ..Default::default()
        };
        let overlay = ClawConfig::default();
        let merged = base.merge(overlay);
        assert_eq!(merged.model.as_deref(), Some("gpt-4"));
        assert_eq!(merged.permission_mode.as_deref(), Some("prompt"));
    }

    #[test]
    fn load_from_path_returns_none_on_missing() {
        assert!(ClawConfig::load_from_path("/tmp/claw-nonexistent-config.json").is_none());
    }

    #[test]
    fn load_from_valid_json() {
        let path = std::env::temp_dir().join(format!("claw-cfg-{}.json", std::process::id()));
        std::fs::write(&path, r#"{"model": "test-model", "max_tokens": 2048}"#).unwrap();
        let config = ClawConfig::load_from_path(&path).unwrap();
        assert_eq!(config.model.as_deref(), Some("test-model"));
        assert_eq!(config.max_tokens, Some(2048));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn discover_instructions_finds_nothing_in_temp() {
        let dir = std::env::temp_dir().join(format!("claw-instr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let results = discover_instructions(&dir);
        assert!(results.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn discover_instructions_finds_agents_md() {
        let dir = std::env::temp_dir().join(format!("claw-instr2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("AGENTS.md"), "# Project Rules\nBe concise.").unwrap();
        let results = discover_instructions(&dir);
        assert_eq!(results.len(), 1);
        assert!(results[0].contains("Be concise"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
