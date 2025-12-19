//! Session management and task tracking for web search/research

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// Status of a task in the session
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskStatus {
    /// Task is pending
    Pending,
    /// Task is currently running
    Running,
    /// Task completed successfully
    Completed,
    /// Task failed
    Failed,
    /// Task was skipped
    Skipped,
}

impl std::fmt::Display for TaskStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TaskStatus::Pending => write!(f, "⏳"),
            TaskStatus::Running => write!(f, "🔄"),
            TaskStatus::Completed => write!(f, "✅"),
            TaskStatus::Failed => write!(f, "❌"),
            TaskStatus::Skipped => write!(f, "⏭️"),
        }
    }
}

/// A task item in the session
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskItem {
    /// Task ID
    pub id: String,
    /// Task description
    pub description: String,
    /// Task status
    pub status: TaskStatus,
    /// Start time
    pub started_at: Option<DateTime<Utc>>,
    /// End time
    pub ended_at: Option<DateTime<Utc>>,
    /// Error message if failed
    pub error: Option<String>,
    /// Associated data (e.g., URL, query)
    pub data: Option<String>,
}

impl TaskItem {
    /// Create a new pending task
    pub fn new(id: &str, description: &str) -> Self {
        Self {
            id: id.to_string(),
            description: description.to_string(),
            status: TaskStatus::Pending,
            started_at: None,
            ended_at: None,
            error: None,
            data: None,
        }
    }

    /// Create a task with associated data
    pub fn with_data(id: &str, description: &str, data: &str) -> Self {
        let mut task = Self::new(id, description);
        task.data = Some(data.to_string());
        task
    }

    /// Mark the task as running
    pub fn start(&mut self) {
        self.status = TaskStatus::Running;
        self.started_at = Some(Utc::now());
    }

    /// Mark the task as completed
    pub fn complete(&mut self) {
        self.status = TaskStatus::Completed;
        self.ended_at = Some(Utc::now());
    }

    /// Mark the task as failed
    pub fn fail(&mut self, error: &str) {
        self.status = TaskStatus::Failed;
        self.ended_at = Some(Utc::now());
        self.error = Some(error.to_string());
    }

    /// Mark the task as skipped
    pub fn skip(&mut self) {
        self.status = TaskStatus::Skipped;
        self.ended_at = Some(Utc::now());
    }

    /// Get duration in seconds if started
    pub fn duration_secs(&self) -> Option<f64> {
        let start = self.started_at?;
        let end = self.ended_at.unwrap_or_else(Utc::now);
        Some((end - start).num_milliseconds() as f64 / 1000.0)
    }
}

/// Session manager for tracking tasks and progress
pub struct SessionManager {
    tasks: Arc<RwLock<Vec<TaskItem>>>,
    task_index: Arc<RwLock<HashMap<String, usize>>>,
}

impl Default for SessionManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionManager {
    /// Create a new session manager
    pub fn new() -> Self {
        Self {
            tasks: Arc::new(RwLock::new(Vec::new())),
            task_index: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Add a task to the session
    pub fn add_task(&self, task: TaskItem) {
        let mut tasks = self.tasks.write().unwrap();
        let mut index = self.task_index.write().unwrap();

        let idx = tasks.len();
        index.insert(task.id.clone(), idx);
        tasks.push(task);
    }

    /// Add multiple tasks
    pub fn add_tasks(&self, new_tasks: Vec<TaskItem>) {
        for task in new_tasks {
            self.add_task(task);
        }
    }

    /// Start a task by ID
    pub fn start_task(&self, id: &str) -> bool {
        let index = self.task_index.read().unwrap();
        if let Some(&idx) = index.get(id) {
            let mut tasks = self.tasks.write().unwrap();
            if let Some(task) = tasks.get_mut(idx) {
                task.start();
                return true;
            }
        }
        false
    }

    /// Complete a task by ID
    pub fn complete_task(&self, id: &str) -> bool {
        let index = self.task_index.read().unwrap();
        if let Some(&idx) = index.get(id) {
            let mut tasks = self.tasks.write().unwrap();
            if let Some(task) = tasks.get_mut(idx) {
                task.complete();
                return true;
            }
        }
        false
    }

    /// Fail a task by ID
    pub fn fail_task(&self, id: &str, error: &str) -> bool {
        let index = self.task_index.read().unwrap();
        if let Some(&idx) = index.get(id) {
            let mut tasks = self.tasks.write().unwrap();
            if let Some(task) = tasks.get_mut(idx) {
                task.fail(error);
                return true;
            }
        }
        false
    }

    /// Skip a task by ID
    pub fn skip_task(&self, id: &str) -> bool {
        let index = self.task_index.read().unwrap();
        if let Some(&idx) = index.get(id) {
            let mut tasks = self.tasks.write().unwrap();
            if let Some(task) = tasks.get_mut(idx) {
                task.skip();
                return true;
            }
        }
        false
    }

    /// Get all tasks
    pub fn get_tasks(&self) -> Vec<TaskItem> {
        self.tasks.read().unwrap().clone()
    }

    /// Get a task by ID
    pub fn get_task(&self, id: &str) -> Option<TaskItem> {
        let index = self.task_index.read().unwrap();
        let tasks = self.tasks.read().unwrap();
        index.get(id).and_then(|&idx| tasks.get(idx).cloned())
    }

    /// Get progress summary
    pub fn progress_summary(&self) -> ProgressSummary {
        let tasks = self.tasks.read().unwrap();
        let total = tasks.len();
        let completed = tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Completed)
            .count();
        let failed = tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Failed)
            .count();
        let running = tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Running)
            .count();
        let pending = tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Pending)
            .count();
        let skipped = tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Skipped)
            .count();

        ProgressSummary {
            total,
            completed,
            failed,
            running,
            pending,
            skipped,
        }
    }

    /// Format tasks for display
    pub fn format_tasks(&self) -> String {
        let tasks = self.tasks.read().unwrap();
        let mut output = String::new();

        for task in tasks.iter() {
            let duration = task
                .duration_secs()
                .map(|d| format!(" ({:.1}s)", d))
                .unwrap_or_default();

            output.push_str(&format!(
                "{} {}{}\n",
                task.status, task.description, duration
            ));

            if let Some(ref error) = task.error {
                output.push_str(&format!("   ❗ {}\n", error));
            }
        }

        output
    }

    /// Clear all tasks
    pub fn clear(&self) {
        let mut tasks = self.tasks.write().unwrap();
        let mut index = self.task_index.write().unwrap();
        tasks.clear();
        index.clear();
    }
}

/// Summary of session progress
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressSummary {
    pub total: usize,
    pub completed: usize,
    pub failed: usize,
    pub running: usize,
    pub pending: usize,
    pub skipped: usize,
}

impl ProgressSummary {
    /// Get completion percentage
    pub fn completion_percentage(&self) -> f64 {
        if self.total == 0 {
            return 100.0;
        }
        ((self.completed + self.skipped) as f64 / self.total as f64) * 100.0
    }

    /// Check if all tasks are done
    pub fn is_done(&self) -> bool {
        self.pending == 0 && self.running == 0
    }
}

impl std::fmt::Display for ProgressSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "[{}/{} completed, {} failed, {} running]",
            self.completed, self.total, self.failed, self.running
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_task_lifecycle() {
        let mut task = TaskItem::new("test-1", "Test task");
        assert_eq!(task.status, TaskStatus::Pending);

        task.start();
        assert_eq!(task.status, TaskStatus::Running);
        assert!(task.started_at.is_some());

        task.complete();
        assert_eq!(task.status, TaskStatus::Completed);
        assert!(task.ended_at.is_some());
    }

    #[test]
    fn test_session_manager() {
        let manager = SessionManager::new();

        manager.add_task(TaskItem::new("t1", "Task 1"));
        manager.add_task(TaskItem::new("t2", "Task 2"));

        assert_eq!(manager.get_tasks().len(), 2);

        manager.start_task("t1");
        manager.complete_task("t1");

        let summary = manager.progress_summary();
        assert_eq!(summary.completed, 1);
        assert_eq!(summary.pending, 1);
    }
}
