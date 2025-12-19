//! Git blame functionality for line-level history

use super::repo::GitRepo;
use anyhow::{Context, Result};
use git2::BlameOptions;
use serde::{Deserialize, Serialize};

/// Blame information for a file
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlameInfo {
    /// File path
    pub file: String,
    /// Blame entries for each line
    pub entries: Vec<BlameEntry>,
}

/// Blame entry for a single line or range
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlameEntry {
    /// Starting line number (1-based)
    pub start_line: u32,
    /// Ending line number (1-based)
    pub end_line: u32,
    /// Commit SHA
    pub commit_sha: String,
    /// Short commit SHA
    pub short_sha: String,
    /// Author name
    pub author: String,
    /// Author email
    pub email: String,
    /// Commit message summary
    pub message: String,
    /// Commit timestamp
    pub timestamp: i64,
    /// Line content (for single-line queries)
    pub content: Option<String>,
}

impl GitRepo {
    /// Get blame information for a file
    pub fn blame_file(&self, file: &str) -> Result<BlameInfo> {
        let mut opts = BlameOptions::new();

        let blame = self
            .inner()
            .blame_file(std::path::Path::new(file), Some(&mut opts))
            .with_context(|| format!("Failed to get blame for file: {}", file))?;

        let mut entries = Vec::new();
        let mut current_entry: Option<BlameEntry> = None;

        for (idx, hunk) in blame.iter().enumerate() {
            let commit_id = hunk.final_commit_id();
            let sig = hunk.final_signature();

            // Get commit message
            let message = if let Ok(commit) = self.inner().find_commit(commit_id) {
                commit
                    .message()
                    .unwrap_or("")
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string()
            } else {
                String::new()
            };

            let entry = BlameEntry {
                start_line: hunk.final_start_line() as u32,
                end_line: (hunk.final_start_line() + hunk.lines_in_hunk() - 1) as u32,
                commit_sha: commit_id.to_string(),
                short_sha: commit_id.to_string()[..7].to_string(),
                author: sig.name().unwrap_or("Unknown").to_string(),
                email: sig.email().unwrap_or("").to_string(),
                message,
                timestamp: sig.when().seconds(),
                content: None,
            };

            // Merge consecutive hunks from the same commit
            if let Some(ref mut prev) = current_entry {
                if prev.commit_sha == entry.commit_sha && prev.end_line + 1 == entry.start_line {
                    prev.end_line = entry.end_line;
                    continue;
                } else {
                    entries.push(prev.clone());
                }
            }
            current_entry = Some(entry);

            // Add last entry
            if idx == blame.len() - 1 {
                if let Some(entry) = current_entry.take() {
                    entries.push(entry);
                }
            }
        }

        // Handle remaining entry
        if let Some(entry) = current_entry {
            if entries
                .last()
                .map(|e| e.start_line != entry.start_line)
                .unwrap_or(true)
            {
                entries.push(entry);
            }
        }

        Ok(BlameInfo {
            file: file.to_string(),
            entries,
        })
    }

    /// Get blame information for a specific line
    pub fn blame_line(&self, file: &str, line: u32) -> Result<BlameEntry> {
        let blame_info = self.blame_file(file)?;

        blame_info
            .entries
            .into_iter()
            .find(|e| e.start_line <= line && line <= e.end_line)
            .with_context(|| format!("No blame info found for {}:{}", file, line))
    }

    /// Search blame history for commits matching a query
    pub fn blame_search(&self, file: &str, query: &str) -> Result<Vec<BlameEntry>> {
        let blame_info = self.blame_file(file)?;
        let query_lower = query.to_lowercase();

        let matches: Vec<BlameEntry> = blame_info
            .entries
            .into_iter()
            .filter(|e| {
                e.message.to_lowercase().contains(&query_lower)
                    || e.author.to_lowercase().contains(&query_lower)
                    || e.commit_sha.starts_with(&query_lower)
            })
            .collect();

        Ok(matches)
    }

    /// Search blame across multiple files for commits matching a query
    pub fn blame_search_files(
        &self,
        files: &[String],
        query: &str,
    ) -> Result<Vec<(String, BlameEntry)>> {
        let mut results = Vec::new();

        for file in files {
            if let Ok(matches) = self.blame_search(file, query) {
                for entry in matches {
                    results.push((file.clone(), entry));
                }
            }
        }

        // Sort by timestamp (most recent first)
        results.sort_by(|a, b| b.1.timestamp.cmp(&a.1.timestamp));

        // Deduplicate by commit SHA
        let mut seen = std::collections::HashSet::new();
        results.retain(|(_, e)| seen.insert(e.commit_sha.clone()));

        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn test_blame_file() {
        let current_dir = env::current_dir().unwrap();
        if let Ok(repo) = GitRepo::open(&current_dir) {
            // Try to blame Cargo.toml which should exist
            let result = repo.blame_file("Cargo.toml");
            assert!(result.is_ok());
            let blame_info = result.unwrap();
            assert!(!blame_info.entries.is_empty());
        }
    }
}
