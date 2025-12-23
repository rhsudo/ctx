//! Parser for change proposal files.

use std::path::Path;

use anyhow::{Context, Result};
use regex::Regex;

use super::{DeltaParser, MarkdownParser};
use crate::spec::schema::{Change, Task, TaskStatus};

/// Parser for change directories.
pub struct ChangeParser;

impl ChangeParser {
    /// Parse a change from its directory.
    pub fn parse_directory(change_dir: &Path) -> Result<Change> {
        let change_id = change_dir
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| anyhow::anyhow!("Invalid change directory name"))?
            .to_string();

        let mut change = Change::new(&change_id);

        // Parse proposal.md
        let proposal_path = change_dir.join("proposal.md");
        if proposal_path.exists() {
            let content = std::fs::read_to_string(&proposal_path)
                .with_context(|| format!("Failed to read {}", proposal_path.display()))?;
            Self::parse_proposal(&mut change, &content);
        }

        // Parse tasks.md
        let tasks_path = change_dir.join("tasks.md");
        if tasks_path.exists() {
            let content = std::fs::read_to_string(&tasks_path)
                .with_context(|| format!("Failed to read {}", tasks_path.display()))?;
            change.tasks = Self::parse_tasks(&content);
        }

        // Parse delta specs in specs/ subdirectory
        let specs_dir = change_dir.join("specs");
        if specs_dir.exists() && specs_dir.is_dir() {
            for entry in std::fs::read_dir(&specs_dir)? {
                let entry = entry?;
                let spec_dir = entry.path();
                if spec_dir.is_dir() {
                    let spec_name = spec_dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or_default()
                        .to_string();

                    let spec_file = spec_dir.join("spec.md");
                    if spec_file.exists() {
                        let content = std::fs::read_to_string(&spec_file)
                            .with_context(|| format!("Failed to read {}", spec_file.display()))?;
                        let deltas = DeltaParser::parse(&spec_name, &content);
                        for delta in deltas {
                            change.add_delta(delta);
                        }
                    }
                }
            }
        }

        Ok(change)
    }

    /// Parse proposal content into a change.
    fn parse_proposal(change: &mut Change, content: &str) {
        let parser = MarkdownParser::new(content);

        // Get title from first H1
        if let Some(title) = parser.title() {
            // Strip "Change: " prefix if present
            let clean_title = title
                .strip_prefix("Change:")
                .or_else(|| title.strip_prefix("change:"))
                .map(|s| s.trim())
                .unwrap_or(&title)
                .to_string();
            change.title = Some(clean_title);
        }

        // Get Why section
        if let Some(why_section) = parser.find_section("Why") {
            change.why = why_section.content.clone();
        }

        // Get What Changes section
        if let Some(what_section) = parser.find_section("What Changes") {
            change.what_changes = what_section.content.clone();
        }
    }

    /// Parse tasks from tasks.md content.
    pub fn parse_tasks(content: &str) -> Vec<Task> {
        let mut tasks = Vec::new();

        // Match task list items: - [ ] or - [x] followed by task description
        let task_pattern = Regex::new(r"(?m)^[-*]\s*\[([xX ])\]\s*(.+)$").unwrap();

        for cap in task_pattern.captures_iter(content) {
            let status = cap.get(1).map(|m| m.as_str()).unwrap_or(" ");
            let description = cap.get(2).map(|m| m.as_str().trim()).unwrap_or("");

            if !description.is_empty() {
                let task = Task {
                    description: description.to_string(),
                    status: if status.eq_ignore_ascii_case("x") {
                        TaskStatus::Completed
                    } else {
                        TaskStatus::Pending
                    },
                };
                tasks.push(task);
            }
        }

        tasks
    }

    /// Update tasks in a tasks.md file.
    pub fn update_tasks_file(content: &str, updates: &[(usize, TaskStatus)]) -> String {
        let mut lines: Vec<String> = content.lines().map(|s| s.to_string()).collect();
        let task_pattern = Regex::new(r"^([-*]\s*)\[([xX ])\](\s*.+)$").unwrap();

        let mut task_index = 0;
        for line in lines.iter_mut() {
            if let Some(caps) = task_pattern.captures(line) {
                // Check if this task should be updated
                for (idx, status) in updates {
                    if *idx == task_index {
                        let prefix = caps.get(1).map(|m| m.as_str()).unwrap_or("- ");
                        let suffix = caps.get(3).map(|m| m.as_str()).unwrap_or("");
                        let marker = match status {
                            TaskStatus::Completed => "x",
                            TaskStatus::Pending => " ",
                        };
                        *line = format!("{}[{}]{}", prefix, marker, suffix);
                        break;
                    }
                }
                task_index += 1;
            }
        }

        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_PROPOSAL: &str = r#"# Change: Add a new feature

## Why

Users need this feature because it improves workflow.

## What Changes

- Add new command
- Update documentation
"#;

    const SAMPLE_TASKS: &str = r#"## Tasks

- [x] First completed task
- [ ] Second pending task
- [x] Third completed task
- [ ] Fourth pending task
"#;

    #[test]
    fn test_parse_proposal() {
        let mut change = Change::new("test");
        ChangeParser::parse_proposal(&mut change, SAMPLE_PROPOSAL);

        assert_eq!(change.title, Some("Add a new feature".to_string()));
        assert!(change.why.contains("workflow"));
        assert!(change.what_changes.contains("new command"));
    }

    #[test]
    fn test_parse_tasks() {
        let tasks = ChangeParser::parse_tasks(SAMPLE_TASKS);

        assert_eq!(tasks.len(), 4);
        assert!(tasks[0].is_completed());
        assert!(!tasks[1].is_completed());
        assert!(tasks[2].is_completed());
        assert!(!tasks[3].is_completed());
    }

    #[test]
    fn test_update_tasks() {
        let updates = vec![(1, TaskStatus::Completed)];
        let result = ChangeParser::update_tasks_file(SAMPLE_TASKS, &updates);

        assert!(result.contains("- [x] Second pending task"));
    }
}
