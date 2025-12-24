//! Processing workflow tracking for AI agent
//!
//! This module provides a markdown-based processing state tracker
//! that maintains visibility into agent activity during multi-step tasks.
//!
//! The processing file (`.ctx/processing.md`) tracks:
//! - Current phase (Initialization, Planning, Execution, Summary)
//! - Task list with completion status
//! - Progress log with timestamped events
//! - Reasoning history for decisions and findings

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::fs;

/// Phases of agent processing workflow
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProcessingPhase {
    /// Initial setup and request analysis
    Initialization,
    /// Generating action plan and tasks
    Planning,
    /// Executing tasks
    Execution,
    /// Summarizing results
    Summary,
    /// Processing complete
    Complete,
}

impl std::fmt::Display for ProcessingPhase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProcessingPhase::Initialization => write!(f, "Initialization"),
            ProcessingPhase::Planning => write!(f, "Planning"),
            ProcessingPhase::Execution => write!(f, "Execution"),
            ProcessingPhase::Summary => write!(f, "Summary"),
            ProcessingPhase::Complete => write!(f, "Complete"),
        }
    }
}

/// Status of a processing task
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    Pending,
    InProgress,
    Completed,
}

/// A task in the processing workflow
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessingTask {
    /// Unique identifier for the task
    pub id: String,
    /// Task description (imperative form)
    pub content: String,
    /// Present participle form for active display
    pub active_form: String,
    /// Current status
    pub status: TaskStatus,
}

impl ProcessingTask {
    /// Create a new pending task
    pub fn new(id: impl Into<String>, content: impl Into<String>, active_form: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            content: content.into(),
            active_form: active_form.into(),
            status: TaskStatus::Pending,
        }
    }

    /// Render as markdown checkbox
    pub fn to_markdown(&self) -> String {
        let checkbox = match self.status {
            TaskStatus::Pending => "[ ]",
            TaskStatus::InProgress => "[~]",
            TaskStatus::Completed => "[x]",
        };
        format!("- {} {}", checkbox, self.content)
    }
}

/// Category of reasoning entry
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningCategory {
    /// A decision that was made
    Decision,
    /// A finding or discovery
    Finding,
    /// A change in approach
    ApproachChange,
    /// A tool call and its results
    ToolCall,
}

impl std::fmt::Display for ReasoningCategory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReasoningCategory::Decision => write!(f, "Decision"),
            ReasoningCategory::Finding => write!(f, "Finding"),
            ReasoningCategory::ApproachChange => write!(f, "Approach Change"),
            ReasoningCategory::ToolCall => write!(f, "Tool Call"),
        }
    }
}

/// An entry in the reasoning history
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReasoningEntry {
    /// When this entry was recorded
    pub timestamp: DateTime<Utc>,
    /// Category of the entry
    pub category: ReasoningCategory,
    /// Main content/description
    pub content: String,
    /// Additional context or rationale
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
}

impl ReasoningEntry {
    /// Create a new reasoning entry
    pub fn new(category: ReasoningCategory, content: impl Into<String>) -> Self {
        Self {
            timestamp: Utc::now(),
            category,
            content: content.into(),
            context: None,
        }
    }

    /// Add context to the entry
    pub fn with_context(mut self, context: impl Into<String>) -> Self {
        self.context = Some(context.into());
        self
    }

    /// Render as markdown
    pub fn to_markdown(&self) -> String {
        let time = self.timestamp.format("%H:%M:%S");
        let mut md = format!("- **[{}]** {}: {}", time, self.category, self.content);
        if let Some(ref ctx) = self.context {
            md.push_str(&format!("\n  - {}", ctx));
        }
        md
    }
}

/// A progress log entry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressEntry {
    /// When this entry was recorded
    pub timestamp: DateTime<Utc>,
    /// Description of what happened
    pub content: String,
}

impl ProgressEntry {
    /// Create a new progress entry
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            timestamp: Utc::now(),
            content: content.into(),
        }
    }

    /// Render as markdown
    pub fn to_markdown(&self) -> String {
        let time = self.timestamp.format("%H:%M:%S");
        format!("- `{}` {}", time, self.content)
    }
}

/// The complete processing state
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessingState {
    /// The original user request
    pub request: String,
    /// Current processing phase
    pub phase: ProcessingPhase,
    /// When processing started
    pub started_at: DateTime<Utc>,
    /// Tasks in the current plan
    pub tasks: Vec<ProcessingTask>,
    /// Progress log entries
    pub progress_log: Vec<ProgressEntry>,
    /// Reasoning history
    pub reasoning_history: Vec<ReasoningEntry>,
    /// Summary (populated at completion)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

impl ProcessingState {
    /// Create a new processing state for a request
    pub fn new(request: impl Into<String>) -> Self {
        Self {
            request: request.into(),
            phase: ProcessingPhase::Initialization,
            started_at: Utc::now(),
            tasks: Vec::new(),
            progress_log: Vec::new(),
            reasoning_history: Vec::new(),
            summary: None,
        }
    }

    /// Advance to the next phase
    pub fn advance_phase(&mut self) {
        self.phase = match self.phase {
            ProcessingPhase::Initialization => ProcessingPhase::Planning,
            ProcessingPhase::Planning => ProcessingPhase::Execution,
            ProcessingPhase::Execution => ProcessingPhase::Summary,
            ProcessingPhase::Summary => ProcessingPhase::Complete,
            ProcessingPhase::Complete => ProcessingPhase::Complete,
        };
        self.progress_log.push(ProgressEntry::new(format!(
            "Entered {} phase",
            self.phase
        )));
    }

    /// Set the phase directly
    pub fn set_phase(&mut self, phase: ProcessingPhase) {
        self.phase = phase;
        self.progress_log.push(ProgressEntry::new(format!(
            "Entered {} phase",
            self.phase
        )));
    }

    /// Add a task to the plan
    pub fn add_task(&mut self, task: ProcessingTask) {
        self.tasks.push(task);
    }

    /// Set all tasks at once (for planning phase)
    pub fn set_tasks(&mut self, tasks: Vec<ProcessingTask>) {
        self.tasks = tasks;
        self.progress_log.push(ProgressEntry::new(format!(
            "Added {} tasks to plan",
            self.tasks.len()
        )));
    }

    /// Update a task's status by ID
    pub fn update_task_status(&mut self, task_id: &str, status: TaskStatus) -> bool {
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
            task.status = status;
            let action = match status {
                TaskStatus::Pending => "reset",
                TaskStatus::InProgress => "started",
                TaskStatus::Completed => "completed",
            };
            self.progress_log.push(ProgressEntry::new(format!(
                "Task {}: {}",
                action, task.content
            )));
            true
        } else {
            false
        }
    }

    /// Mark a task as in progress
    pub fn start_task(&mut self, task_id: &str) -> bool {
        self.update_task_status(task_id, TaskStatus::InProgress)
    }

    /// Mark a task as completed
    pub fn complete_task(&mut self, task_id: &str) -> bool {
        self.update_task_status(task_id, TaskStatus::Completed)
    }

    /// Add a progress log entry
    pub fn log_progress(&mut self, content: impl Into<String>) {
        self.progress_log.push(ProgressEntry::new(content));
    }

    /// Record a decision
    pub fn record_decision(&mut self, content: impl Into<String>, context: Option<String>) {
        let mut entry = ReasoningEntry::new(ReasoningCategory::Decision, content);
        if let Some(ctx) = context {
            entry = entry.with_context(ctx);
        }
        self.reasoning_history.push(entry);
    }

    /// Record a finding
    pub fn record_finding(&mut self, content: impl Into<String>, context: Option<String>) {
        let mut entry = ReasoningEntry::new(ReasoningCategory::Finding, content);
        if let Some(ctx) = context {
            entry = entry.with_context(ctx);
        }
        self.reasoning_history.push(entry);
    }

    /// Record an approach change
    pub fn record_approach_change(&mut self, content: impl Into<String>, context: Option<String>) {
        let mut entry = ReasoningEntry::new(ReasoningCategory::ApproachChange, content);
        if let Some(ctx) = context {
            entry = entry.with_context(ctx);
        }
        self.reasoning_history.push(entry);
    }

    /// Record a tool call with its key findings
    pub fn record_tool_call(
        &mut self,
        tool_name: &str,
        args_summary: &str,
        key_findings: Option<String>,
    ) {
        let content = format!("`{}`: {}", tool_name, args_summary);
        let mut entry = ReasoningEntry::new(ReasoningCategory::ToolCall, content);
        if let Some(findings) = key_findings {
            entry = entry.with_context(findings);
        }
        self.reasoning_history.push(entry);
    }

    /// Set the summary
    pub fn set_summary(&mut self, summary: impl Into<String>) {
        self.summary = Some(summary.into());
    }

    /// Check if all tasks are completed
    pub fn all_tasks_completed(&self) -> bool {
        !self.tasks.is_empty() && self.tasks.iter().all(|t| t.status == TaskStatus::Completed)
    }

    /// Get completion percentage
    pub fn completion_percentage(&self) -> f32 {
        if self.tasks.is_empty() {
            return 0.0;
        }
        let completed = self.tasks.iter().filter(|t| t.status == TaskStatus::Completed).count();
        (completed as f32 / self.tasks.len() as f32) * 100.0
    }

    /// Render the state as markdown
    pub fn to_markdown(&self) -> String {
        let mut md = String::new();

        // Header
        md.push_str("# Processing\n\n");

        // Request
        md.push_str("## Request\n\n");
        md.push_str(&self.request);
        md.push_str("\n\n");

        // Phase status
        md.push_str("## Status\n\n");
        let phases = [
            ("Initialization", ProcessingPhase::Initialization),
            ("Planning", ProcessingPhase::Planning),
            ("Execution", ProcessingPhase::Execution),
            ("Summary", ProcessingPhase::Summary),
        ];
        for (name, phase) in phases {
            let marker = if self.phase == phase {
                "▶"
            } else if self.phase as u8 > phase as u8 {
                "✓"
            } else {
                "○"
            };
            md.push_str(&format!("{} {}\n", marker, name));
        }
        md.push('\n');

        // Tasks
        if !self.tasks.is_empty() {
            md.push_str("## Tasks\n\n");
            let completed = self.tasks.iter().filter(|t| t.status == TaskStatus::Completed).count();
            md.push_str(&format!(
                "Progress: {}/{} ({:.0}%)\n\n",
                completed,
                self.tasks.len(),
                self.completion_percentage()
            ));
            for task in &self.tasks {
                md.push_str(&task.to_markdown());
                md.push('\n');
            }
            md.push('\n');
        }

        // Progress log (last 20 entries)
        if !self.progress_log.is_empty() {
            md.push_str("## Progress Log\n\n");
            let start = if self.progress_log.len() > 20 {
                self.progress_log.len() - 20
            } else {
                0
            };
            for entry in &self.progress_log[start..] {
                md.push_str(&entry.to_markdown());
                md.push('\n');
            }
            md.push('\n');
        }

        // Reasoning history
        if !self.reasoning_history.is_empty() {
            md.push_str("## Reasoning\n\n");
            for entry in &self.reasoning_history {
                md.push_str(&entry.to_markdown());
                md.push('\n');
            }
            md.push('\n');
        }

        // Summary
        if let Some(ref summary) = self.summary {
            md.push_str("## Summary\n\n");
            md.push_str(summary);
            md.push_str("\n\n");
        }

        // Footer
        md.push_str("---\n");
        md.push_str(&format!(
            "_Started: {}_\n",
            self.started_at.format("%Y-%m-%d %H:%M:%S UTC")
        ));

        md
    }
}

/// Configuration for processing tracking
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessingConfig {
    /// Enable processing tracking (default: true)
    #[serde(default = "default_enabled")]
    pub enabled: bool,

    /// Path to processing file (default: ".ctx/processing.md")
    #[serde(default = "default_file_path")]
    pub file_path: PathBuf,

    /// Directory for archived processing files (default: ".ai/")
    #[serde(default = "default_archive_dir")]
    pub archive_dir: PathBuf,

    /// Automatically archive on successful completion (default: true)
    #[serde(default = "default_auto_archive")]
    pub auto_archive: bool,
}

fn default_enabled() -> bool {
    true
}

fn default_file_path() -> PathBuf {
    PathBuf::from(".ctx/processing.md")
}

fn default_archive_dir() -> PathBuf {
    PathBuf::from(".ai")
}

fn default_auto_archive() -> bool {
    true
}

impl Default for ProcessingConfig {
    fn default() -> Self {
        Self {
            enabled: default_enabled(),
            file_path: default_file_path(),
            archive_dir: default_archive_dir(),
            auto_archive: default_auto_archive(),
        }
    }
}

/// Manages processing state persistence
pub struct ProcessingTracker {
    config: ProcessingConfig,
    root_dir: PathBuf,
    state: Option<ProcessingState>,
}

impl ProcessingTracker {
    /// Create a new processing tracker
    pub fn new(root_dir: impl AsRef<Path>, config: ProcessingConfig) -> Self {
        Self {
            config,
            root_dir: root_dir.as_ref().to_path_buf(),
            state: None,
        }
    }

    /// Create with default config
    pub fn with_defaults(root_dir: impl AsRef<Path>) -> Self {
        Self::new(root_dir, ProcessingConfig::default())
    }

    /// Check if processing is enabled
    pub fn is_enabled(&self) -> bool {
        self.config.enabled
    }

    /// Get the processing file path
    pub fn file_path(&self) -> PathBuf {
        self.root_dir.join(&self.config.file_path)
    }

    /// Get the archive directory path
    pub fn archive_dir(&self) -> PathBuf {
        self.root_dir.join(&self.config.archive_dir)
    }

    /// Check if there's an active processing state
    pub fn has_active_processing(&self) -> bool {
        self.state.is_some()
    }

    /// Get the current state
    pub fn state(&self) -> Option<&ProcessingState> {
        self.state.as_ref()
    }

    /// Get mutable state
    pub fn state_mut(&mut self) -> Option<&mut ProcessingState> {
        self.state.as_mut()
    }

    /// Initialize a new processing session
    pub async fn initialize(&mut self, request: impl Into<String>) -> Result<()> {
        if !self.config.enabled {
            return Ok(());
        }

        let state = ProcessingState::new(request);
        self.state = Some(state);
        self.save().await
    }

    /// Load existing processing state from file
    pub async fn load(&mut self) -> Result<bool> {
        let path = self.file_path();
        if !path.exists() {
            return Ok(false);
        }

        // For now, we just check if file exists - full parsing would require markdown parsing
        // The state is primarily for new sessions, existing files are loaded for display
        Ok(true)
    }

    /// Save the current state to file
    pub async fn save(&self) -> Result<()> {
        if !self.config.enabled {
            return Ok(());
        }

        let Some(ref state) = self.state else {
            return Ok(());
        };

        let path = self.file_path();

        // Create parent directory if needed
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).await?;
        }

        let content = state.to_markdown();
        fs::write(&path, &content)
            .await
            .with_context(|| format!("Failed to write processing file: {}", path.display()))?;

        Ok(())
    }

    /// Advance to next phase and save
    pub async fn advance_phase(&mut self) -> Result<()> {
        if let Some(ref mut state) = self.state {
            state.advance_phase();
            self.save().await?;
        }
        Ok(())
    }

    /// Set phase directly and save
    pub async fn set_phase(&mut self, phase: ProcessingPhase) -> Result<()> {
        if let Some(ref mut state) = self.state {
            state.set_phase(phase);
            self.save().await?;
        }
        Ok(())
    }

    /// Set tasks and save
    pub async fn set_tasks(&mut self, tasks: Vec<ProcessingTask>) -> Result<()> {
        if let Some(ref mut state) = self.state {
            state.set_tasks(tasks);
            self.save().await?;
        }
        Ok(())
    }

    /// Start a task and save
    pub async fn start_task(&mut self, task_id: &str) -> Result<bool> {
        if let Some(ref mut state) = self.state {
            let updated = state.start_task(task_id);
            if updated {
                self.save().await?;
            }
            Ok(updated)
        } else {
            Ok(false)
        }
    }

    /// Complete a task and save
    pub async fn complete_task(&mut self, task_id: &str) -> Result<bool> {
        if let Some(ref mut state) = self.state {
            let updated = state.complete_task(task_id);
            if updated {
                self.save().await?;
            }
            Ok(updated)
        } else {
            Ok(false)
        }
    }

    /// Log progress and save
    pub async fn log_progress(&mut self, content: impl Into<String>) -> Result<()> {
        if let Some(ref mut state) = self.state {
            state.log_progress(content);
            self.save().await?;
        }
        Ok(())
    }

    /// Record a decision and save
    pub async fn record_decision(
        &mut self,
        content: impl Into<String>,
        context: Option<String>,
    ) -> Result<()> {
        if let Some(ref mut state) = self.state {
            state.record_decision(content, context);
            self.save().await?;
        }
        Ok(())
    }

    /// Record a finding and save
    pub async fn record_finding(
        &mut self,
        content: impl Into<String>,
        context: Option<String>,
    ) -> Result<()> {
        if let Some(ref mut state) = self.state {
            state.record_finding(content, context);
            self.save().await?;
        }
        Ok(())
    }

    /// Record an approach change and save
    pub async fn record_approach_change(
        &mut self,
        content: impl Into<String>,
        context: Option<String>,
    ) -> Result<()> {
        if let Some(ref mut state) = self.state {
            state.record_approach_change(content, context);
            self.save().await?;
        }
        Ok(())
    }

    /// Record a tool call and save
    pub async fn record_tool_call(
        &mut self,
        tool_name: &str,
        args_summary: &str,
        key_findings: Option<String>,
    ) -> Result<()> {
        if let Some(ref mut state) = self.state {
            state.record_tool_call(tool_name, args_summary, key_findings);
            self.save().await?;
        }
        Ok(())
    }

    /// Set summary and save
    pub async fn set_summary(&mut self, summary: impl Into<String>) -> Result<()> {
        if let Some(ref mut state) = self.state {
            state.set_summary(summary);
            self.save().await?;
        }
        Ok(())
    }

    /// Generate archive filename from the current state
    fn generate_archive_filename(&self) -> String {
        let date = Utc::now().format("%Y-%m-%d");
        let slug = self
            .state
            .as_ref()
            .map(|s| {
                // Generate slug from first ~50 chars of request
                let request = &s.request;
                let slug: String = request
                    .chars()
                    .take(50)
                    .map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
                    .collect();
                // Clean up consecutive dashes
                let mut result = String::new();
                let mut last_was_dash = false;
                for c in slug.chars() {
                    if c == '-' {
                        if !last_was_dash {
                            result.push(c);
                        }
                        last_was_dash = true;
                    } else {
                        result.push(c);
                        last_was_dash = false;
                    }
                }
                result.trim_matches('-').to_string()
            })
            .unwrap_or_else(|| "unknown".to_string());

        format!("{}-processing-{}.md", date, slug)
    }

    /// Archive the current processing file
    pub async fn archive(&mut self) -> Result<Option<PathBuf>> {
        if !self.config.enabled || self.state.is_none() {
            return Ok(None);
        }

        let source_path = self.file_path();
        if !source_path.exists() {
            return Ok(None);
        }

        let archive_dir = self.archive_dir();
        fs::create_dir_all(&archive_dir).await?;

        let filename = self.generate_archive_filename();
        let dest_path = archive_dir.join(&filename);

        // Add archive metadata header
        let content = fs::read_to_string(&source_path).await?;
        let archive_content = format!(
            "<!-- Archived: {} -->\n<!-- Original: {} -->\n\n{}",
            Utc::now().format("%Y-%m-%d %H:%M:%S UTC"),
            source_path.display(),
            content
        );

        fs::write(&dest_path, archive_content).await?;
        fs::remove_file(&source_path).await?;

        self.state = None;

        Ok(Some(dest_path))
    }

    /// Clear the processing file without archiving
    pub async fn clear(&mut self) -> Result<bool> {
        let path = self.file_path();
        if path.exists() {
            fs::remove_file(&path).await?;
            self.state = None;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Complete processing with summary and optional auto-archive
    pub async fn complete(&mut self, summary: impl Into<String>) -> Result<Option<PathBuf>> {
        self.set_summary(summary).await?;
        self.set_phase(ProcessingPhase::Complete).await?;

        if self.config.auto_archive {
            self.archive().await
        } else {
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_processing_task_markdown() {
        let task = ProcessingTask::new("1", "Add authentication", "Adding authentication");
        assert_eq!(task.to_markdown(), "- [ ] Add authentication");

        let mut completed_task = ProcessingTask::new("2", "Write tests", "Writing tests");
        completed_task.status = TaskStatus::Completed;
        assert_eq!(completed_task.to_markdown(), "- [x] Write tests");
    }

    #[test]
    fn test_reasoning_entry_markdown() {
        let entry = ReasoningEntry::new(ReasoningCategory::Decision, "Use async/await pattern");
        assert!(entry.to_markdown().contains("Decision"));
        assert!(entry.to_markdown().contains("Use async/await pattern"));

        let entry_with_context = ReasoningEntry::new(ReasoningCategory::Finding, "Found bug")
            .with_context("In file.rs line 42");
        assert!(entry_with_context.to_markdown().contains("Finding"));
        assert!(entry_with_context.to_markdown().contains("In file.rs line 42"));
    }

    #[test]
    fn test_processing_state_phases() {
        let mut state = ProcessingState::new("Test request");
        assert_eq!(state.phase, ProcessingPhase::Initialization);

        state.advance_phase();
        assert_eq!(state.phase, ProcessingPhase::Planning);

        state.advance_phase();
        assert_eq!(state.phase, ProcessingPhase::Execution);

        state.advance_phase();
        assert_eq!(state.phase, ProcessingPhase::Summary);

        state.advance_phase();
        assert_eq!(state.phase, ProcessingPhase::Complete);
    }

    #[test]
    fn test_processing_state_tasks() {
        let mut state = ProcessingState::new("Test request");

        let tasks = vec![
            ProcessingTask::new("1", "Task 1", "Doing task 1"),
            ProcessingTask::new("2", "Task 2", "Doing task 2"),
        ];
        state.set_tasks(tasks);
        assert_eq!(state.tasks.len(), 2);

        assert!(!state.all_tasks_completed());
        assert_eq!(state.completion_percentage(), 0.0);

        state.complete_task("1");
        assert_eq!(state.completion_percentage(), 50.0);

        state.complete_task("2");
        assert!(state.all_tasks_completed());
        assert_eq!(state.completion_percentage(), 100.0);
    }

    #[test]
    fn test_processing_state_markdown() {
        let mut state = ProcessingState::new("Add authentication feature");
        state.set_tasks(vec![
            ProcessingTask::new("1", "Create auth module", "Creating auth module"),
        ]);
        state.record_decision("Use JWT for tokens", Some("Industry standard".to_string()));
        state.log_progress("Started implementation");

        let md = state.to_markdown();
        assert!(md.contains("# Processing"));
        assert!(md.contains("Add authentication feature"));
        assert!(md.contains("Create auth module"));
        assert!(md.contains("Decision"));
        assert!(md.contains("Use JWT for tokens"));
    }

    #[tokio::test]
    async fn test_processing_tracker_save_load() {
        let temp_dir = TempDir::new().unwrap();
        let mut tracker = ProcessingTracker::with_defaults(temp_dir.path());

        tracker.initialize("Test task").await.unwrap();
        assert!(tracker.has_active_processing());

        let file_path = tracker.file_path();
        assert!(file_path.exists());

        let content = tokio::fs::read_to_string(&file_path).await.unwrap();
        assert!(content.contains("Test task"));
    }

    #[tokio::test]
    async fn test_processing_tracker_archive() {
        let temp_dir = TempDir::new().unwrap();
        let mut tracker = ProcessingTracker::with_defaults(temp_dir.path());

        tracker.initialize("Archive test task").await.unwrap();
        let archive_path = tracker.archive().await.unwrap();

        assert!(archive_path.is_some());
        let archive_path = archive_path.unwrap();
        assert!(archive_path.exists());
        assert!(archive_path.to_string_lossy().contains("processing-archive-test-task"));

        // Original file should be removed
        assert!(!tracker.file_path().exists());
    }

    #[tokio::test]
    async fn test_processing_tracker_clear() {
        let temp_dir = TempDir::new().unwrap();
        let mut tracker = ProcessingTracker::with_defaults(temp_dir.path());

        tracker.initialize("Clear test").await.unwrap();
        assert!(tracker.file_path().exists());

        let cleared = tracker.clear().await.unwrap();
        assert!(cleared);
        assert!(!tracker.file_path().exists());
        assert!(!tracker.has_active_processing());
    }

    #[tokio::test]
    async fn test_processing_tracker_disabled() {
        let temp_dir = TempDir::new().unwrap();
        let config = ProcessingConfig {
            enabled: false,
            ..Default::default()
        };
        let mut tracker = ProcessingTracker::new(temp_dir.path(), config);

        tracker.initialize("Disabled test").await.unwrap();
        assert!(!tracker.file_path().exists());
        assert!(!tracker.has_active_processing());
    }
}
