//! Tool executor for agent
//!
//! Executes tool calls by invoking the appropriate handlers.

use anyhow::{Context, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;

/// Executes tool calls for the agent
pub struct ToolExecutor {
    root_dir: PathBuf,
    index_name: Option<String>,
}

impl ToolExecutor {
    /// Create a new tool executor
    pub fn new(root_dir: PathBuf) -> Self {
        Self {
            root_dir,
            index_name: None,
        }
    }

    /// Set the index name for search operations
    pub fn with_index(mut self, index_name: &str) -> Self {
        self.index_name = Some(index_name.to_string());
        self
    }

    /// Execute a tool call and return the result
    pub async fn execute(&self, tool_name: &str, arguments: &Value) -> Result<String> {
        match tool_name {
            "read_file" => self.read_file(arguments).await,
            "write_file" => self.write_file(arguments).await,
            "list_files" => self.list_files(arguments).await,
            "search_code" => self.search_code(arguments).await,
            "grep_code" => self.grep_code(arguments).await,
            "query_structure" => self.query_structure(arguments).await,
            _ => Err(anyhow::anyhow!("Unknown tool: {}", tool_name)),
        }
    }

    /// Read file contents
    async fn read_file(&self, args: &Value) -> Result<String> {
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("path is required"))?;

        let full_path = self.resolve_path(path);

        let content = tokio::fs::read_to_string(&full_path)
            .await
            .with_context(|| format!("Failed to read file: {}", full_path.display()))?;

        Ok(content)
    }

    /// Write file contents
    async fn write_file(&self, args: &Value) -> Result<String> {
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("path is required"))?;

        let content = args
            .get("content")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("content is required"))?;

        let full_path = self.resolve_path(path);

        // Create parent directories if needed
        if let Some(parent) = full_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }

        tokio::fs::write(&full_path, content)
            .await
            .with_context(|| format!("Failed to write file: {}", full_path.display()))?;

        Ok(format!("Successfully wrote {} bytes to {}", content.len(), path))
    }

    /// List files in a directory
    async fn list_files(&self, args: &Value) -> Result<String> {
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("path is required"))?;

        let pattern = args.get("pattern").and_then(|v| v.as_str());

        let full_path = self.resolve_path(path);

        let mut files = Vec::new();

        for entry in WalkDir::new(&full_path)
            .max_depth(2)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let entry_path = entry.path();

            // Skip directories
            if entry_path.is_dir() {
                continue;
            }

            // Apply pattern filter if provided
            if let Some(pat) = pattern {
                let file_name = entry_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !glob_match(pat, file_name) {
                    continue;
                }
            }

            // Get relative path
            if let Ok(rel_path) = entry_path.strip_prefix(&full_path) {
                files.push(rel_path.display().to_string());
            }
        }

        files.sort();
        Ok(files.join("\n"))
    }

    /// Search code using semantic search
    async fn search_code(&self, args: &Value) -> Result<String> {
        let query = args
            .get("query")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("query is required"))?;

        let _limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;

        // For now, use a simple grep-like search as fallback
        // In a full implementation, this would use ctx-search's SearchEngine
        let output = Command::new("grep")
            .args(["-rn", "--include=*.rs", "--include=*.py", "--include=*.ts", query])
            .current_dir(&self.root_dir)
            .output();

        match output {
            Ok(output) => {
                let stdout = String::from_utf8_lossy(&output.stdout);
                if stdout.is_empty() {
                    Ok("No results found".to_string())
                } else {
                    // Limit output
                    let lines: Vec<&str> = stdout.lines().take(20).collect();
                    Ok(lines.join("\n"))
                }
            }
            Err(e) => Ok(format!("Search failed: {}", e)),
        }
    }

    /// Grep for patterns in code
    async fn grep_code(&self, args: &Value) -> Result<String> {
        let pattern = args
            .get("pattern")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("pattern is required"))?;

        let path = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
        let file_pattern = args.get("file_pattern").and_then(|v| v.as_str());

        let search_path = self.resolve_path(path);

        let mut grep_args = vec!["-rn".to_string()];

        if let Some(fp) = file_pattern {
            grep_args.push(format!("--include={}", fp));
        }

        grep_args.push(pattern.to_string());
        grep_args.push(search_path.display().to_string());

        let output = Command::new("grep").args(&grep_args).output();

        match output {
            Ok(output) => {
                let stdout = String::from_utf8_lossy(&output.stdout);
                if stdout.is_empty() {
                    Ok("No matches found".to_string())
                } else {
                    let lines: Vec<&str> = stdout.lines().take(30).collect();
                    Ok(lines.join("\n"))
                }
            }
            Err(e) => Ok(format!("Grep failed: {}", e)),
        }
    }

    /// Query code structure
    async fn query_structure(&self, args: &Value) -> Result<String> {
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("path is required"))?;

        let full_path = self.resolve_path(path);

        // Simple implementation: use grep to find function/struct/class definitions
        let patterns = [
            "fn [a-zA-Z_]",      // Rust functions
            "pub fn [a-zA-Z_]",  // Rust public functions
            "struct [A-Z]",     // Rust structs
            "impl [A-Z]",       // Rust impl blocks
            "def [a-zA-Z_]",    // Python functions
            "class [A-Z]",      // Python/JS classes
            "function [a-zA-Z_]", // JS functions
        ];

        let mut results = Vec::new();

        for pattern in patterns {
            let output = Command::new("grep")
                .args(["-rn", "-E", pattern])
                .current_dir(&full_path)
                .output();

            if let Ok(output) = output {
                let stdout = String::from_utf8_lossy(&output.stdout);
                for line in stdout.lines().take(10) {
                    results.push(line.to_string());
                }
            }
        }

        if results.is_empty() {
            Ok("No code structures found".to_string())
        } else {
            results.sort();
            results.dedup();
            Ok(results.join("\n"))
        }
    }

    /// Resolve a path relative to root_dir
    fn resolve_path(&self, path: &str) -> PathBuf {
        let path = Path::new(path);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root_dir.join(path)
        }
    }
}

/// Simple glob matching for file patterns
fn glob_match(pattern: &str, name: &str) -> bool {
    if pattern == "*" {
        return true;
    }

    if let Some(ext) = pattern.strip_prefix("*.") {
        return name.ends_with(&format!(".{}", ext));
    }

    name.contains(pattern)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_glob_match() {
        assert!(glob_match("*.rs", "main.rs"));
        assert!(!glob_match("*.rs", "main.py"));
        assert!(glob_match("*", "anything.txt"));
    }
}
