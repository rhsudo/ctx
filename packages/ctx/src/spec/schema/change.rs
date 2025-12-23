//! Change data model representing a proposed change.

use serde::{Deserialize, Serialize};

use super::Delta;

/// Task status in a change's task list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    /// Task not yet started
    Pending,
    /// Task completed
    Completed,
}

/// A task in a change's task list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    /// Task description
    pub description: String,
    /// Task completion status
    pub status: TaskStatus,
}

impl Task {
    /// Create a new pending task.
    pub fn pending(description: impl Into<String>) -> Self {
        Self {
            description: description.into(),
            status: TaskStatus::Pending,
        }
    }

    /// Create a completed task.
    pub fn completed(description: impl Into<String>) -> Self {
        Self {
            description: description.into(),
            status: TaskStatus::Completed,
        }
    }

    /// Check if this task is completed.
    pub fn is_completed(&self) -> bool {
        matches!(self.status, TaskStatus::Completed)
    }
}

/// A proposed change with deltas to apply to specs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// Change ID (directory name)
    pub id: String,

    /// Change title (from first heading)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,

    /// Why this change is needed
    pub why: String,

    /// What changes will be made
    pub what_changes: String,

    /// Delta operations to apply
    pub deltas: Vec<Delta>,

    /// Task list for implementation
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub tasks: Vec<Task>,
}

impl Change {
    /// Create a new change.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: None,
            why: String::new(),
            what_changes: String::new(),
            deltas: Vec::new(),
            tasks: Vec::new(),
        }
    }

    /// Set the title.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set the why section.
    pub fn with_why(mut self, why: impl Into<String>) -> Self {
        self.why = why.into();
        self
    }

    /// Set the what changes section.
    pub fn with_what_changes(mut self, what_changes: impl Into<String>) -> Self {
        self.what_changes = what_changes.into();
        self
    }

    /// Add a delta.
    pub fn add_delta(&mut self, delta: Delta) {
        self.deltas.push(delta);
    }

    /// Add a task.
    pub fn add_task(&mut self, task: Task) {
        self.tasks.push(task);
    }

    /// Get the count of deltas.
    pub fn delta_count(&self) -> usize {
        self.deltas.len()
    }

    /// Get the total task count.
    pub fn task_count(&self) -> usize {
        self.tasks.len()
    }

    /// Get the count of completed tasks.
    pub fn completed_task_count(&self) -> usize {
        self.tasks.iter().filter(|t| t.is_completed()).count()
    }

    /// Get task completion as "X/Y" format.
    pub fn task_progress(&self) -> String {
        format!("{}/{}", self.completed_task_count(), self.task_count())
    }

    /// Check if all tasks are completed.
    pub fn is_complete(&self) -> bool {
        !self.tasks.is_empty() && self.tasks.iter().all(|t| t.is_completed())
    }

    /// Get affected spec names from deltas.
    pub fn affected_specs(&self) -> Vec<&str> {
        let mut specs: Vec<&str> = self.deltas.iter().map(|d| d.spec.as_str()).collect();
        specs.sort();
        specs.dedup();
        specs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::schema::{Requirement, Scenario};

    #[test]
    fn test_change_creation() {
        let change = Change::new("add-feature")
            .with_title("Add a new feature")
            .with_why("Users need this feature");

        assert_eq!(change.id, "add-feature");
        assert_eq!(change.title, Some("Add a new feature".to_string()));
        assert!(change.why.contains("need"));
    }

    #[test]
    fn test_task_progress() {
        let mut change = Change::new("test");
        change.add_task(Task::completed("Task 1"));
        change.add_task(Task::pending("Task 2"));
        change.add_task(Task::pending("Task 3"));

        assert_eq!(change.task_progress(), "1/3");
        assert!(!change.is_complete());
    }

    #[test]
    fn test_affected_specs() {
        let mut change = Change::new("test");
        change.add_delta(Delta::added(
            "cli",
            vec![Requirement::new(
                "Test",
                vec![Scenario::new("- **WHEN** X\n- **THEN** Y")],
            )],
        ));
        change.add_delta(Delta::added(
            "auth",
            vec![Requirement::new(
                "Test2",
                vec![Scenario::new("- **WHEN** A\n- **THEN** B")],
            )],
        ));

        let specs = change.affected_specs();
        assert_eq!(specs.len(), 2);
        assert!(specs.contains(&"cli"));
        assert!(specs.contains(&"auth"));
    }
}
