use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

// ── Filesystem Sandbox ──────────────────────────────────────────────

/// Restricts file operations to a workspace root directory.
#[derive(Debug, Clone)]
pub struct FilesystemSandbox {
    root: PathBuf,
}

impl FilesystemSandbox {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Check if a path is within the sandbox. Resolves symlinks and `..` traversal.
    pub fn validate(&self, path: &Path) -> Result<PathBuf, String> {
        let resolved = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        };

        // For existing paths, use real canonical resolution
        if let Ok(canonical) = resolved.canonicalize() {
            let root_canonical = self.root.canonicalize().unwrap_or_else(|_| self.root.clone());
            return if canonical.starts_with(&root_canonical) {
                Ok(canonical)
            } else {
                Err(format!(
                    "path '{}' escapes workspace root '{}'",
                    path.display(),
                    self.root.display()
                ))
            };
        }

        // For non-existent paths, normalize manually
        let mut components = Vec::new();
        for component in resolved.components() {
            match component {
                std::path::Component::ParentDir => {
                    components.pop();
                }
                std::path::Component::CurDir => {}
                c => components.push(c.as_os_str().to_owned()),
            }
        }
        let normalized: PathBuf = components.iter().collect();

        let root_canonical = self.root.canonicalize().unwrap_or_else(|_| self.root.clone());
        let root_normalized: PathBuf = {
            let mut parts = Vec::new();
            for component in root_canonical.components() {
                match component {
                    std::path::Component::ParentDir => { parts.pop(); }
                    std::path::Component::CurDir => {}
                    c => parts.push(c.as_os_str().to_owned()),
                }
            }
            parts.iter().collect()
        };

        if normalized.starts_with(&root_normalized) {
            Ok(normalized)
        } else {
            Err(format!(
                "path '{}' escapes workspace root '{}'",
                path.display(),
                self.root.display()
            ))
        }
    }
}

// ── Bash Command Policy ─────────────────────────────────────────────

/// Block dangerous bash command patterns.
#[derive(Debug, Clone)]
pub struct BashPolicy {
    blocked_patterns: Vec<String>,
}

impl BashPolicy {
    pub fn default_policy() -> Self {
        Self {
            blocked_patterns: vec![
                "rm -rf /".to_string(),
                "rm -rf /*".to_string(),
                "mkfs".to_string(),
                "dd if=".to_string(),
                ":(){:|:&};:".to_string(),
                "> /dev/sd".to_string(),
                "chmod -R 777 /".to_string(),
            ],
        }
    }

    pub fn with_blocked(mut self, pattern: impl Into<String>) -> Self {
        self.blocked_patterns.push(pattern.into());
        self
    }

    pub fn check(&self, command: &str) -> Result<(), String> {
        let normalized = command.trim().to_lowercase();
        for pattern in &self.blocked_patterns {
            if normalized.contains(&pattern.to_lowercase()) {
                return Err(format!("command blocked by policy: matches '{pattern}'"));
            }
        }
        Ok(())
    }
}

// ── Audit Trail ─────────────────────────────────────────────────────

#[derive(Debug, Clone, serde::Serialize)]
pub struct AuditEntry {
    pub timestamp_ms: u64,
    pub tool_name: String,
    pub input_preview: String,
    pub outcome: String,
    pub duration_ms: u64,
}

#[derive(Debug)]
pub struct AuditLog {
    entries: Vec<AuditEntry>,
    log_path: Option<PathBuf>,
}

impl AuditLog {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            entries: Vec::new(),
            log_path: path,
        }
    }

    pub fn record(&mut self, entry: AuditEntry) {
        if let Some(path) = &self.log_path {
            if let Ok(mut file) = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                if let Ok(json) = serde_json::to_string(&entry) {
                    let _ = writeln!(file, "{json}");
                }
            }
        }
        self.entries.push(entry);
    }

    pub fn entries(&self) -> &[AuditEntry] {
        &self.entries
    }

    pub fn summary(&self) -> String {
        let total = self.entries.len();
        let errors = self.entries.iter().filter(|e| e.outcome == "error").count();
        format!("{total} tool executions, {errors} errors")
    }
}

// ── Rate Limiter ────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct RateLimits {
    pub max_tool_calls_per_turn: usize,
    pub max_tool_calls_per_session: usize,
    pub max_tokens_per_session: u32,
}

impl Default for RateLimits {
    fn default() -> Self {
        Self {
            max_tool_calls_per_turn: 50,
            max_tool_calls_per_session: 500,
            max_tokens_per_session: 1_000_000,
        }
    }
}

#[derive(Debug)]
pub struct RateLimiter {
    limits: RateLimits,
    turn_calls: usize,
    session_calls: usize,
    session_tokens: u32,
}

impl RateLimiter {
    pub fn new(limits: RateLimits) -> Self {
        Self {
            limits,
            turn_calls: 0,
            session_calls: 0,
            session_tokens: 0,
        }
    }

    pub fn check_tool_call(&self) -> Result<(), String> {
        if self.turn_calls >= self.limits.max_tool_calls_per_turn {
            return Err(format!(
                "rate limit: exceeded {} tool calls per turn",
                self.limits.max_tool_calls_per_turn
            ));
        }
        if self.session_calls >= self.limits.max_tool_calls_per_session {
            return Err(format!(
                "rate limit: exceeded {} tool calls per session",
                self.limits.max_tool_calls_per_session
            ));
        }
        Ok(())
    }

    pub fn check_tokens(&self, additional: u32) -> Result<(), String> {
        if self.session_tokens + additional > self.limits.max_tokens_per_session {
            return Err(format!(
                "rate limit: would exceed {} tokens per session",
                self.limits.max_tokens_per_session
            ));
        }
        Ok(())
    }

    pub fn record_tool_call(&mut self) {
        self.turn_calls += 1;
        self.session_calls += 1;
    }

    pub fn record_tokens(&mut self, tokens: u32) {
        self.session_tokens += tokens;
    }

    pub fn new_turn(&mut self) {
        self.turn_calls = 0;
    }
}

// ── Undo / Rollback ─────────────────────────────────────────────────

#[derive(Debug, Clone)]
struct FileBackup {
    path: PathBuf,
    content: Option<String>,
    was_new: bool,
}

/// Tracks file changes for undo support.
#[derive(Debug)]
pub struct UndoStack {
    backups: VecDeque<FileBackup>,
    max_entries: usize,
}

impl UndoStack {
    pub fn new(max_entries: usize) -> Self {
        Self {
            backups: VecDeque::new(),
            max_entries,
        }
    }

    /// Save the current content of a file before modifying it.
    pub fn save_before_write(&mut self, path: &Path) {
        let content = fs::read_to_string(path).ok();
        let was_new = content.is_none();
        self.backups.push_back(FileBackup {
            path: path.to_path_buf(),
            content,
            was_new,
        });
        if self.backups.len() > self.max_entries {
            self.backups.pop_front();
        }
    }

    /// Undo the most recent file change.
    pub fn undo(&mut self) -> Result<String, String> {
        let backup = self.backups.pop_back().ok_or("nothing to undo")?;

        if backup.was_new {
            fs::remove_file(&backup.path)
                .map_err(|e| format!("failed to remove '{}': {e}", backup.path.display()))?;
            Ok(format!("Removed newly created file: {}", backup.path.display()))
        } else if let Some(content) = &backup.content {
            fs::write(&backup.path, content)
                .map_err(|e| format!("failed to restore '{}': {e}", backup.path.display()))?;
            Ok(format!("Restored: {}", backup.path.display()))
        } else {
            Err("no backup content available".to_string())
        }
    }

    pub fn depth(&self) -> usize {
        self.backups.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_allows_paths_within_root() {
        let root = std::env::temp_dir().join(format!("claw-sb-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let valid = root.join("some_file.txt");
        fs::write(&valid, "test").unwrap();
        let sandbox = FilesystemSandbox::new(&root);
        assert!(sandbox.validate(&valid).is_ok());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn sandbox_blocks_traversal() {
        let root = std::env::temp_dir().join(format!("claw-sandbox-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let sandbox = FilesystemSandbox::new(&root);
        let escape = root.join("../../etc/passwd");
        let result = sandbox.validate(&escape);
        assert!(result.is_err());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn bash_policy_blocks_dangerous() {
        let policy = BashPolicy::default_policy();
        assert!(policy.check("rm -rf /").is_err());
        assert!(policy.check("echo hello").is_ok());
    }

    #[test]
    fn bash_policy_custom_blocked() {
        let policy = BashPolicy::default_policy().with_blocked("DROP TABLE");
        assert!(policy.check("psql -c 'DROP TABLE users'").is_err());
    }

    #[test]
    fn audit_log_records() {
        let mut log = AuditLog::new(None);
        log.record(AuditEntry {
            timestamp_ms: 1234,
            tool_name: "bash".into(),
            input_preview: "echo hi".into(),
            outcome: "ok".into(),
            duration_ms: 50,
        });
        assert_eq!(log.entries().len(), 1);
        assert!(log.summary().contains("1 tool executions"));
    }

    #[test]
    fn rate_limiter_blocks_excess() {
        let mut rl = RateLimiter::new(RateLimits {
            max_tool_calls_per_turn: 2,
            max_tool_calls_per_session: 5,
            max_tokens_per_session: 100,
        });
        rl.record_tool_call();
        rl.record_tool_call();
        assert!(rl.check_tool_call().is_err());
        rl.new_turn();
        assert!(rl.check_tool_call().is_ok());
    }

    #[test]
    fn rate_limiter_tracks_tokens() {
        let mut rl = RateLimiter::new(RateLimits {
            max_tool_calls_per_turn: 100,
            max_tool_calls_per_session: 100,
            max_tokens_per_session: 1000,
        });
        rl.record_tokens(900);
        assert!(rl.check_tokens(50).is_ok());
        assert!(rl.check_tokens(200).is_err());
    }

    #[test]
    fn undo_stack_restores_file() {
        let dir = std::env::temp_dir().join(format!("claw-undo-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.txt");
        fs::write(&path, "original").unwrap();

        let mut stack = UndoStack::new(10);
        stack.save_before_write(&path);
        fs::write(&path, "modified").unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "modified");
        let msg = stack.undo().unwrap();
        assert!(msg.contains("Restored"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "original");

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn undo_stack_removes_new_file() {
        let dir = std::env::temp_dir().join(format!("claw-undo2-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("new.txt");

        let mut stack = UndoStack::new(10);
        stack.save_before_write(&path);
        fs::write(&path, "new content").unwrap();

        assert!(path.exists());
        let msg = stack.undo().unwrap();
        assert!(msg.contains("Removed"));
        assert!(!path.exists());

        fs::remove_dir_all(&dir).ok();
    }
}
