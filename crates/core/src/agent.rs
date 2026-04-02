use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

// ── Sub-Agent System ────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentTask {
    pub id: String,
    pub description: String,
    pub prompt: String,
    #[serde(default)]
    pub context: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AgentStatus {
    Pending,
    Running,
    Completed { result: String },
    Failed { error: String },
}

impl AgentStatus {
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Completed { .. } | Self::Failed { .. })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentResult {
    pub task_id: String,
    pub status: AgentStatus,
    pub output: Option<String>,
    pub tokens_used: u32,
}

/// Manages sub-agent tasks and their results.
pub struct AgentOrchestrator {
    tasks: BTreeMap<String, AgentTask>,
    results: Arc<Mutex<BTreeMap<String, AgentResult>>>,
    next_id: u32,
}

impl AgentOrchestrator {
    pub fn new() -> Self {
        Self {
            tasks: BTreeMap::new(),
            results: Arc::new(Mutex::new(BTreeMap::new())),
            next_id: 0,
        }
    }

    pub fn create_task(&mut self, description: &str, prompt: &str) -> AgentTask {
        let id = format!("agent-{}", self.next_id);
        self.next_id += 1;

        let task = AgentTask {
            id: id.clone(),
            description: description.to_string(),
            prompt: prompt.to_string(),
            context: Value::Null,
        };

        self.tasks.insert(id, task.clone());
        task
    }

    pub fn record_result(&self, result: AgentResult) {
        if let Ok(mut results) = self.results.lock() {
            results.insert(result.task_id.clone(), result);
        }
    }

    pub fn get_result(&self, task_id: &str) -> Option<AgentResult> {
        self.results.lock().ok()?.get(task_id).cloned()
    }

    pub fn all_results(&self) -> Vec<AgentResult> {
        self.results
            .lock()
            .map(|r| r.values().cloned().collect())
            .unwrap_or_default()
    }

    pub fn pending_tasks(&self) -> Vec<&AgentTask> {
        self.tasks
            .values()
            .filter(|t| {
                self.results
                    .lock()
                    .ok()
                    .map_or(true, |r| !r.contains_key(&t.id))
            })
            .collect()
    }
}

impl Default for AgentOrchestrator {
    fn default() -> Self {
        Self::new()
    }
}

// ── Agent Communication ─────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AgentMessage {
    Progress {
        agent_id: String,
        message: String,
        percent: Option<u8>,
    },
    Clarification {
        agent_id: String,
        question: String,
    },
    FileLock {
        agent_id: String,
        path: String,
        acquired: bool,
    },
    Complete {
        agent_id: String,
        result: String,
    },
}

/// Simple file lock manager for coordinating agents.
pub struct FileLockManager {
    locks: Arc<Mutex<BTreeMap<String, String>>>,
}

impl FileLockManager {
    pub fn new() -> Self {
        Self {
            locks: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    pub fn acquire(&self, path: &str, agent_id: &str) -> bool {
        if let Ok(mut locks) = self.locks.lock() {
            if locks.contains_key(path) {
                false
            } else {
                locks.insert(path.to_string(), agent_id.to_string());
                true
            }
        } else {
            false
        }
    }

    pub fn release(&self, path: &str, agent_id: &str) -> bool {
        if let Ok(mut locks) = self.locks.lock() {
            if locks.get(path).map_or(false, |id| id == agent_id) {
                locks.remove(path);
                true
            } else {
                false
            }
        } else {
            false
        }
    }

    pub fn is_locked(&self, path: &str) -> bool {
        self.locks
            .lock()
            .map_or(false, |locks| locks.contains_key(path))
    }
}

impl Default for FileLockManager {
    fn default() -> Self {
        Self::new()
    }
}

// ── Plan-Execute Pattern ────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub title: String,
    pub steps: Vec<PlanStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanStep {
    pub id: usize,
    pub description: String,
    pub status: StepStatus,
    #[serde(default)]
    pub result: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepStatus {
    Pending,
    InProgress,
    Completed,
    Failed,
    Skipped,
}

impl Plan {
    pub fn new(title: impl Into<String>, descriptions: Vec<String>) -> Self {
        let steps = descriptions
            .into_iter()
            .enumerate()
            .map(|(i, desc)| PlanStep {
                id: i + 1,
                description: desc,
                status: StepStatus::Pending,
                result: None,
            })
            .collect();

        Self {
            title: title.into(),
            steps,
        }
    }

    pub fn next_pending(&self) -> Option<&PlanStep> {
        self.steps.iter().find(|s| s.status == StepStatus::Pending)
    }

    pub fn mark_in_progress(&mut self, step_id: usize) {
        if let Some(step) = self.steps.iter_mut().find(|s| s.id == step_id) {
            step.status = StepStatus::InProgress;
        }
    }

    pub fn mark_completed(&mut self, step_id: usize, result: String) {
        if let Some(step) = self.steps.iter_mut().find(|s| s.id == step_id) {
            step.status = StepStatus::Completed;
            step.result = Some(result);
        }
    }

    pub fn mark_failed(&mut self, step_id: usize, error: String) {
        if let Some(step) = self.steps.iter_mut().find(|s| s.id == step_id) {
            step.status = StepStatus::Failed;
            step.result = Some(error);
        }
    }

    pub fn is_complete(&self) -> bool {
        self.steps
            .iter()
            .all(|s| matches!(s.status, StepStatus::Completed | StepStatus::Skipped))
    }

    pub fn progress_summary(&self) -> String {
        let total = self.steps.len();
        let done = self.steps
            .iter()
            .filter(|s| s.status == StepStatus::Completed)
            .count();
        let failed = self.steps
            .iter()
            .filter(|s| s.status == StepStatus::Failed)
            .count();
        format!("{done}/{total} completed, {failed} failed")
    }

    pub fn render(&self) -> String {
        let mut output = format!("# {}\n\n", self.title);
        for step in &self.steps {
            let icon = match step.status {
                StepStatus::Pending => "○",
                StepStatus::InProgress => "◑",
                StepStatus::Completed => "●",
                StepStatus::Failed => "✗",
                StepStatus::Skipped => "⊘",
            };
            output.push_str(&format!("{} {}. {}\n", icon, step.id, step.description));
            if let Some(result) = &step.result {
                let preview: String = result.chars().take(80).collect();
                output.push_str(&format!("    → {preview}\n"));
            }
        }
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orchestrator_creates_tasks() {
        let mut orch = AgentOrchestrator::new();
        let t1 = orch.create_task("fix bug", "find and fix the null pointer");
        let t2 = orch.create_task("add tests", "add unit tests");

        assert_ne!(t1.id, t2.id);
        assert_eq!(orch.pending_tasks().len(), 2);
    }

    #[test]
    fn orchestrator_records_results() {
        let mut orch = AgentOrchestrator::new();
        let task = orch.create_task("task", "do something");

        orch.record_result(AgentResult {
            task_id: task.id.clone(),
            status: AgentStatus::Completed {
                result: "done".into(),
            },
            output: Some("output".into()),
            tokens_used: 100,
        });

        let result = orch.get_result(&task.id).unwrap();
        assert!(result.status.is_terminal());
        assert_eq!(orch.all_results().len(), 1);
    }

    #[test]
    fn file_lock_manager() {
        let flm = FileLockManager::new();
        assert!(flm.acquire("src/main.rs", "agent-0"));
        assert!(!flm.acquire("src/main.rs", "agent-1"));
        assert!(flm.is_locked("src/main.rs"));
        assert!(flm.release("src/main.rs", "agent-0"));
        assert!(!flm.is_locked("src/main.rs"));
        assert!(flm.acquire("src/main.rs", "agent-1"));
    }

    #[test]
    fn plan_lifecycle() {
        let mut plan = Plan::new("Refactor", vec![
            "Extract function".into(),
            "Rename variables".into(),
            "Run tests".into(),
        ]);

        assert_eq!(plan.steps.len(), 3);
        assert!(!plan.is_complete());

        let next = plan.next_pending().unwrap();
        assert_eq!(next.id, 1);

        plan.mark_in_progress(1);
        plan.mark_completed(1, "Done".into());
        plan.mark_completed(2, "Done".into());
        plan.mark_completed(3, "All pass".into());

        assert!(plan.is_complete());
        assert!(plan.progress_summary().contains("3/3"));
    }

    #[test]
    fn plan_render() {
        let mut plan = Plan::new("Test", vec!["Step A".into(), "Step B".into()]);
        plan.mark_completed(1, "ok".into());
        let rendered = plan.render();
        assert!(rendered.contains("●"));
        assert!(rendered.contains("○"));
    }

    #[test]
    fn agent_message_variants() {
        let msg = AgentMessage::Progress {
            agent_id: "a0".into(),
            message: "working".into(),
            percent: Some(50),
        };
        let json = serde_json::to_string(&msg).unwrap();
        assert!(json.contains("Progress"));
    }
}
