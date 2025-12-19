//! Git repository operations

use anyhow::{Context, Result};
use git2::{Repository, StatusOptions};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Represents a git repository
pub struct GitRepo {
    repo: Repository,
    workdir: PathBuf,
}

/// Repository status
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum GitStatus {
    /// Repository is clean (no uncommitted changes)
    Clean,
    /// Repository has uncommitted changes
    Dirty(Vec<String>),
    /// Path is not a git repository
    NotARepo,
}

/// Information about a commit
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitInfo {
    /// Commit SHA
    pub sha: String,
    /// Short SHA (first 7 characters)
    pub short_sha: String,
    /// Author name
    pub author: String,
    /// Author email
    pub email: String,
    /// Commit message (first line)
    pub message: String,
    /// Commit timestamp (Unix epoch)
    pub timestamp: i64,
}

impl GitRepo {
    /// Open a git repository at the given path
    pub fn open(path: &Path) -> Result<Self> {
        let repo = Repository::discover(path)
            .with_context(|| format!("Failed to open git repository at {}", path.display()))?;

        let workdir = repo
            .workdir()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| path.to_path_buf());

        Ok(Self { repo, workdir })
    }

    /// Check if a path is inside a git repository
    pub fn is_git_repo(path: &Path) -> bool {
        Repository::discover(path).is_ok()
    }

    /// Get the repository status
    pub fn status(&self) -> Result<GitStatus> {
        let mut opts = StatusOptions::new();
        opts.include_untracked(true).recurse_untracked_dirs(true);

        let statuses = self.repo.statuses(Some(&mut opts))?;

        if statuses.is_empty() {
            Ok(GitStatus::Clean)
        } else {
            let files: Vec<String> = statuses
                .iter()
                .filter_map(|e| e.path().map(String::from))
                .take(20)
                .collect();
            Ok(GitStatus::Dirty(files))
        }
    }

    /// Get the working directory path
    pub fn workdir(&self) -> &Path {
        &self.workdir
    }

    /// Parse a git reference (commit SHA, branch name, HEAD~n, etc.)
    pub fn resolve_ref(&self, reference: &str) -> Result<git2::Oid> {
        // Handle HEAD~n syntax
        if reference.starts_with("HEAD~") || reference.starts_with("HEAD^") {
            let obj = self.repo.revparse_single(reference)?;
            return Ok(obj.id());
        }

        // Handle HEAD
        if reference == "HEAD" {
            let head = self.repo.head()?;
            return head.target().context("HEAD has no target");
        }

        // Try as a commit SHA
        if let Ok(oid) = git2::Oid::from_str(reference) {
            if self.repo.find_commit(oid).is_ok() {
                return Ok(oid);
            }
        }

        // Try as a branch name
        if let Ok(branch) = self.repo.find_branch(reference, git2::BranchType::Local) {
            if let Some(target) = branch.get().target() {
                return Ok(target);
            }
        }

        // Try as a remote branch
        if let Ok(branch) = self.repo.find_branch(reference, git2::BranchType::Remote) {
            if let Some(target) = branch.get().target() {
                return Ok(target);
            }
        }

        // Try as a general reference
        let obj = self
            .repo
            .revparse_single(reference)
            .with_context(|| format!("Cannot resolve reference: {}", reference))?;
        Ok(obj.id())
    }

    /// Get commit information for a given reference
    pub fn get_commit_info(&self, reference: &str) -> Result<CommitInfo> {
        let oid = self.resolve_ref(reference)?;
        let commit = self.repo.find_commit(oid)?;

        let author = commit.author();
        let message = commit
            .message()
            .unwrap_or("")
            .lines()
            .next()
            .unwrap_or("")
            .to_string();

        Ok(CommitInfo {
            sha: oid.to_string(),
            short_sha: oid.to_string()[..7].to_string(),
            author: author.name().unwrap_or("Unknown").to_string(),
            email: author.email().unwrap_or("").to_string(),
            message,
            timestamp: commit.time().seconds(),
        })
    }

    /// Get the underlying git2 Repository
    pub(crate) fn inner(&self) -> &Repository {
        &self.repo
    }

    /// List files changed between two refs
    pub fn changed_files(&self, base_ref: &str, head_ref: &str) -> Result<Vec<String>> {
        let base_oid = self.resolve_ref(base_ref)?;
        let head_oid = self.resolve_ref(head_ref)?;

        let base_commit = self.repo.find_commit(base_oid)?;
        let head_commit = self.repo.find_commit(head_oid)?;

        let base_tree = base_commit.tree()?;
        let head_tree = head_commit.tree()?;

        let diff = self
            .repo
            .diff_tree_to_tree(Some(&base_tree), Some(&head_tree), None)?;

        let mut files = Vec::new();
        diff.foreach(
            &mut |delta, _| {
                if let Some(path) = delta.new_file().path() {
                    files.push(path.to_string_lossy().to_string());
                } else if let Some(path) = delta.old_file().path() {
                    files.push(path.to_string_lossy().to_string());
                }
                true
            },
            None,
            None,
            None,
        )?;

        files.sort();
        files.dedup();
        Ok(files)
    }

    /// Get the current branch name
    pub fn current_branch(&self) -> Result<Option<String>> {
        let head = self.repo.head()?;
        Ok(head.shorthand().map(String::from))
    }

    /// List all tracked files in the repository
    pub fn tracked_files(&self) -> Result<Vec<String>> {
        let index = self.repo.index()?;
        let mut files = Vec::new();

        for entry in index.iter() {
            let path = String::from_utf8_lossy(&entry.path).to_string();
            files.push(path);
        }

        files.sort();
        Ok(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn test_is_git_repo() {
        let current_dir = env::current_dir().unwrap();
        // This test assumes we're running in a git repository
        assert!(GitRepo::is_git_repo(&current_dir));
    }

    #[test]
    fn test_open_repo() {
        let current_dir = env::current_dir().unwrap();
        let result = GitRepo::open(&current_dir);
        assert!(result.is_ok());
    }
}
