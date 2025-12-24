//! Todo tracking for AI agent
//!
//! This module provides a simple file-based todo storage system
//! that the agent can use to track tasks via function calls.

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::fs;
use uuid::Uuid;

/// Status of a todo item
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TodoStatus {
    Pending,
    InProgress,
    Completed,
}

impl std::fmt::Display for TodoStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TodoStatus::Pending => write!(f, "pending"),
            TodoStatus::InProgress => write!(f, "in_progress"),
            TodoStatus::Completed => write!(f, "completed"),
        }
    }
}

impl std::str::FromStr for TodoStatus {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.to_lowercase().as_str() {
            "pending" => Ok(TodoStatus::Pending),
            "in_progress" | "in-progress" | "inprogress" => Ok(TodoStatus::InProgress),
            "completed" | "complete" | "done" => Ok(TodoStatus::Completed),
            _ => Err(anyhow::anyhow!("Invalid status: {}", s)),
        }
    }
}

/// A todo item
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Todo {
    /// Unique identifier
    pub id: String,
    /// Content/description of the todo
    pub content: String,
    /// Current status
    pub status: TodoStatus,
    /// When the todo was created
    pub created_at: DateTime<Utc>,
    /// When the todo was last updated
    pub updated_at: DateTime<Utc>,
    /// Optional file path this todo is associated with
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    /// Optional line number in the file
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_number: Option<u32>,
}

impl Todo {
    /// Create a new todo
    pub fn new(content: impl Into<String>) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4().to_string()[..8].to_string(),
            content: content.into(),
            status: TodoStatus::Pending,
            created_at: now,
            updated_at: now,
            file_path: None,
            line_number: None,
        }
    }

    /// Create a new todo with file context
    pub fn with_file(content: impl Into<String>, file_path: impl Into<String>, line: u32) -> Self {
        let mut todo = Self::new(content);
        todo.file_path = Some(file_path.into());
        todo.line_number = Some(line);
        todo
    }
}

/// Storage container for todos
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TodoStore {
    pub todos: Vec<Todo>,
}

/// Todo storage manager
pub struct TodoStorage {
    storage_path: PathBuf,
}

impl TodoStorage {
    /// Create a new todo storage at the given root directory
    pub fn new(root_dir: &Path) -> Self {
        let storage_path = root_dir.join(".ctx").join("agent-todos.json");
        Self { storage_path }
    }

    /// Create a new todo storage from a path
    pub fn from_path(storage_path: PathBuf) -> Self {
        Self { storage_path }
    }

    /// Get the storage path
    pub fn path(&self) -> &Path {
        &self.storage_path
    }

    /// Load todos from storage
    pub async fn load(&self) -> Result<TodoStore> {
        if !self.storage_path.exists() {
            return Ok(TodoStore::default());
        }

        let content = fs::read_to_string(&self.storage_path)
            .await
            .with_context(|| format!("Failed to read todos from {}", self.storage_path.display()))?;

        let store: TodoStore = serde_json::from_str(&content)
            .with_context(|| "Failed to parse todos file")?;

        Ok(store)
    }

    /// Save todos to storage
    pub async fn save(&self, store: &TodoStore) -> Result<()> {
        // Create parent directory if needed
        if let Some(parent) = self.storage_path.parent() {
            fs::create_dir_all(parent).await?;
        }

        let content = serde_json::to_string_pretty(store)?;
        fs::write(&self.storage_path, content)
            .await
            .with_context(|| format!("Failed to write todos to {}", self.storage_path.display()))?;

        Ok(())
    }

    /// Create a new todo
    pub async fn create(&self, content: impl Into<String>) -> Result<Todo> {
        let mut store = self.load().await?;
        let todo = Todo::new(content);
        store.todos.push(todo.clone());
        self.save(&store).await?;
        Ok(todo)
    }

    /// Create a todo with file context
    pub async fn create_with_file(
        &self,
        content: impl Into<String>,
        file_path: impl Into<String>,
        line: u32,
    ) -> Result<Todo> {
        let mut store = self.load().await?;
        let todo = Todo::with_file(content, file_path, line);
        store.todos.push(todo.clone());
        self.save(&store).await?;
        Ok(todo)
    }

    /// Update a todo's status
    pub async fn update_status(&self, id: &str, status: TodoStatus) -> Result<Todo> {
        let mut store = self.load().await?;

        let todo = store
            .todos
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| anyhow::anyhow!("Todo not found: {}", id))?;

        todo.status = status;
        todo.updated_at = Utc::now();
        let updated = todo.clone();

        self.save(&store).await?;
        Ok(updated)
    }

    /// Update a todo's content
    pub async fn update_content(&self, id: &str, content: impl Into<String>) -> Result<Todo> {
        let mut store = self.load().await?;

        let todo = store
            .todos
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| anyhow::anyhow!("Todo not found: {}", id))?;

        todo.content = content.into();
        todo.updated_at = Utc::now();
        let updated = todo.clone();

        self.save(&store).await?;
        Ok(updated)
    }

    /// Get a todo by ID
    pub async fn get(&self, id: &str) -> Result<Option<Todo>> {
        let store = self.load().await?;
        Ok(store.todos.into_iter().find(|t| t.id == id))
    }

    /// List all todos
    pub async fn list(&self) -> Result<Vec<Todo>> {
        let store = self.load().await?;
        Ok(store.todos)
    }

    /// List todos filtered by status
    pub async fn list_by_status(&self, status: TodoStatus) -> Result<Vec<Todo>> {
        let store = self.load().await?;
        Ok(store.todos.into_iter().filter(|t| t.status == status).collect())
    }

    /// Delete a todo by ID
    pub async fn delete(&self, id: &str) -> Result<bool> {
        let mut store = self.load().await?;
        let len_before = store.todos.len();
        store.todos.retain(|t| t.id != id);
        let deleted = store.todos.len() < len_before;

        if deleted {
            self.save(&store).await?;
        }

        Ok(deleted)
    }

    /// Mark a todo as completed
    pub async fn complete(&self, id: &str) -> Result<Todo> {
        self.update_status(id, TodoStatus::Completed).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[tokio::test]
    async fn test_create_todo() {
        let temp_dir = TempDir::new().unwrap();
        let storage = TodoStorage::new(temp_dir.path());

        let todo = storage.create("Test task").await.unwrap();
        assert_eq!(todo.content, "Test task");
        assert_eq!(todo.status, TodoStatus::Pending);
        assert!(!todo.id.is_empty());
    }

    #[tokio::test]
    async fn test_list_todos() {
        let temp_dir = TempDir::new().unwrap();
        let storage = TodoStorage::new(temp_dir.path());

        storage.create("Task 1").await.unwrap();
        storage.create("Task 2").await.unwrap();

        let todos = storage.list().await.unwrap();
        assert_eq!(todos.len(), 2);
    }

    #[tokio::test]
    async fn test_update_status() {
        let temp_dir = TempDir::new().unwrap();
        let storage = TodoStorage::new(temp_dir.path());

        let todo = storage.create("Test task").await.unwrap();
        let updated = storage.update_status(&todo.id, TodoStatus::Completed).await.unwrap();

        assert_eq!(updated.status, TodoStatus::Completed);
        assert!(updated.updated_at > updated.created_at);
    }

    #[tokio::test]
    async fn test_complete_todo() {
        let temp_dir = TempDir::new().unwrap();
        let storage = TodoStorage::new(temp_dir.path());

        let todo = storage.create("Test task").await.unwrap();
        let completed = storage.complete(&todo.id).await.unwrap();

        assert_eq!(completed.status, TodoStatus::Completed);
    }

    #[tokio::test]
    async fn test_delete_todo() {
        let temp_dir = TempDir::new().unwrap();
        let storage = TodoStorage::new(temp_dir.path());

        let todo = storage.create("Test task").await.unwrap();
        let deleted = storage.delete(&todo.id).await.unwrap();
        assert!(deleted);

        let todos = storage.list().await.unwrap();
        assert!(todos.is_empty());
    }

    #[tokio::test]
    async fn test_todo_with_file_context() {
        let temp_dir = TempDir::new().unwrap();
        let storage = TodoStorage::new(temp_dir.path());

        let todo = storage
            .create_with_file("Fix this function", "src/main.rs", 42)
            .await
            .unwrap();

        assert_eq!(todo.file_path, Some("src/main.rs".to_string()));
        assert_eq!(todo.line_number, Some(42));
    }

    #[test]
    fn test_status_parsing() {
        assert_eq!("pending".parse::<TodoStatus>().unwrap(), TodoStatus::Pending);
        assert_eq!("in_progress".parse::<TodoStatus>().unwrap(), TodoStatus::InProgress);
        assert_eq!("in-progress".parse::<TodoStatus>().unwrap(), TodoStatus::InProgress);
        assert_eq!("completed".parse::<TodoStatus>().unwrap(), TodoStatus::Completed);
        assert_eq!("done".parse::<TodoStatus>().unwrap(), TodoStatus::Completed);
    }
}
