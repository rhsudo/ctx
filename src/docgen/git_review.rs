//! Git review workflow for documentation generation
//!
//! Provides a safe review workflow that:
//! 1. Creates a temporary preview branch
//! 2. Commits generated documentation
//! 3. Prompts user to approve or reject
//! 4. On approve: applies changes as staged on original branch
//! 5. On reject: deletes temp branch, no changes

use anyhow::{Context, Result};
use git2::{
    DiffOptions, IndexAddOption, Repository, ResetType, Signature, StatusOptions, StatusShow,
};
use std::io::{self, Write};
use std::path::Path;

/// Result of checking git repository status
#[derive(Debug)]
pub enum GitStatus {
    /// Repository is clean and ready for review workflow
    Clean,
    /// Working directory has uncommitted changes
    Dirty(Vec<String>),
    /// Not a git repository
    NotARepo,
}

/// Summary of changes for display to user
#[derive(Debug, Default)]
pub struct ChangeSummary {
    pub files_added: Vec<String>,
    pub files_modified: Vec<String>,
    pub files_deleted: Vec<String>,
    pub total_insertions: usize,
    pub total_deletions: usize,
}

impl ChangeSummary {
    pub fn is_empty(&self) -> bool {
        self.files_added.is_empty()
            && self.files_modified.is_empty()
            && self.files_deleted.is_empty()
    }

    pub fn total_files(&self) -> usize {
        self.files_added.len() + self.files_modified.len() + self.files_deleted.len()
    }
}

/// Git review workflow manager
pub struct GitReview {
    repo: Repository,
    original_branch: String,
    original_head: git2::Oid,
    preview_branch: String,
    docs_path: String,
}

impl GitReview {
    /// Initialize git review workflow for a repository
    pub fn new(repo_path: &Path, docs_path: &str) -> Result<Self> {
        let repo = Repository::discover(repo_path).context("Failed to discover git repository")?;

        let (original_branch, original_head) = {
            let head = repo.head().context("Failed to get HEAD")?;
            let branch = head.shorthand().unwrap_or("HEAD").to_string();
            let oid = head.target().context("Failed to get HEAD commit")?;
            (branch, oid)
        };

        let timestamp = chrono::Utc::now().timestamp();
        let preview_branch = format!("docgen-preview-{}", timestamp);

        Ok(Self {
            repo,
            original_branch,
            original_head,
            preview_branch,
            docs_path: docs_path.to_string(),
        })
    }

    /// Check if repository is clean
    pub fn check_status(repo_path: &Path) -> GitStatus {
        let repo = match Repository::discover(repo_path) {
            Ok(r) => r,
            Err(_) => return GitStatus::NotARepo,
        };

        let mut opts = StatusOptions::new();
        opts.show(StatusShow::IndexAndWorkdir);
        opts.include_untracked(true);

        let statuses = match repo.statuses(Some(&mut opts)) {
            Ok(s) => s,
            Err(_) => return GitStatus::NotARepo,
        };

        let dirty_files: Vec<String> = statuses
            .iter()
            .filter_map(|entry| {
                let status = entry.status();
                if status.is_wt_new()
                    || status.is_wt_modified()
                    || status.is_wt_deleted()
                    || status.is_index_new()
                    || status.is_index_modified()
                    || status.is_index_deleted()
                {
                    entry.path().map(|p| p.to_string())
                } else {
                    None
                }
            })
            .collect();

        if dirty_files.is_empty() {
            GitStatus::Clean
        } else {
            GitStatus::Dirty(dirty_files)
        }
    }

    /// Create and checkout preview branch
    pub fn create_preview_branch(&self) -> Result<()> {
        let head_commit = self
            .repo
            .find_commit(self.original_head)
            .context("Failed to find HEAD commit")?;

        self.repo
            .branch(&self.preview_branch, &head_commit, false)
            .context("Failed to create preview branch")?;

        let refname = format!("refs/heads/{}", self.preview_branch);
        let obj = self
            .repo
            .revparse_single(&refname)
            .context("Failed to find preview branch")?;

        self.repo
            .checkout_tree(&obj, None)
            .context("Failed to checkout preview branch")?;

        self.repo
            .set_head(&refname)
            .context("Failed to set HEAD to preview branch")?;

        Ok(())
    }

    /// Stage and commit changes to documentation
    pub fn commit_changes(&self, message: &str) -> Result<git2::Oid> {
        let mut index = self.repo.index().context("Failed to get index")?;

        index
            .add_all([&self.docs_path], IndexAddOption::DEFAULT, None)
            .context("Failed to stage documentation changes")?;

        index.write().context("Failed to write index")?;

        let tree_id = index.write_tree().context("Failed to write tree")?;
        let tree = self
            .repo
            .find_tree(tree_id)
            .context("Failed to find tree")?;

        let head = self.repo.head().context("Failed to get HEAD")?;
        let parent = head
            .peel_to_commit()
            .context("Failed to peel HEAD to commit")?;

        let sig = Signature::now("docgen", "docgen@ctx.local")
            .context("Failed to create signature")?;

        let commit_id = self
            .repo
            .commit(Some("HEAD"), &sig, &sig, message, &tree, &[&parent])
            .context("Failed to create commit")?;

        Ok(commit_id)
    }

    /// Get summary of changes between original HEAD and current HEAD
    pub fn get_change_summary(&self) -> Result<ChangeSummary> {
        let original_commit = self
            .repo
            .find_commit(self.original_head)
            .context("Failed to find original commit")?;

        let head = self.repo.head().context("Failed to get HEAD")?;
        let current_commit = head
            .peel_to_commit()
            .context("Failed to get current commit")?;

        let original_tree = original_commit
            .tree()
            .context("Failed to get original tree")?;
        let current_tree = current_commit
            .tree()
            .context("Failed to get current tree")?;

        let mut diff_opts = DiffOptions::new();
        let diff = self
            .repo
            .diff_tree_to_tree(
                Some(&original_tree),
                Some(&current_tree),
                Some(&mut diff_opts),
            )
            .context("Failed to create diff")?;

        let stats = diff.stats().context("Failed to get diff stats")?;

        let mut summary = ChangeSummary {
            total_insertions: stats.insertions(),
            total_deletions: stats.deletions(),
            ..Default::default()
        };

        diff.foreach(
            &mut |delta, _| {
                let path = delta
                    .new_file()
                    .path()
                    .or_else(|| delta.old_file().path())
                    .and_then(|p| p.to_str())
                    .unwrap_or("unknown")
                    .to_string();

                match delta.status() {
                    git2::Delta::Added => summary.files_added.push(path),
                    git2::Delta::Modified => summary.files_modified.push(path),
                    git2::Delta::Deleted => summary.files_deleted.push(path),
                    _ => {}
                }
                true
            },
            None,
            None,
            None,
        )
        .context("Failed to iterate diff")?;

        Ok(summary)
    }

    /// Display change summary and prompt user for approval
    pub fn prompt_approval(&self, summary: &ChangeSummary) -> Result<bool> {
        use colored::Colorize;

        println!("\n{}", "═".repeat(60).bright_blue());
        println!("{}", " Documentation Changes Summary ".bright_blue().bold());
        println!("{}", "═".repeat(60).bright_blue());

        if !summary.files_added.is_empty() {
            println!("\n{}", "Files Added:".green().bold());
            for file in &summary.files_added {
                println!("  + {}", file.green());
            }
        }

        if !summary.files_modified.is_empty() {
            println!("\n{}", "Files Modified:".yellow().bold());
            for file in &summary.files_modified {
                println!("  ~ {}", file.yellow());
            }
        }

        if !summary.files_deleted.is_empty() {
            println!("\n{}", "Files Deleted:".red().bold());
            for file in &summary.files_deleted {
                println!("  - {}", file.red());
            }
        }

        println!(
            "\n{}: {} files changed, {} insertions(+), {} deletions(-)",
            "Summary".bold(),
            summary.total_files(),
            summary.total_insertions,
            summary.total_deletions
        );

        println!("{}", "═".repeat(60).bright_blue());

        print!("\n{} ", "Approve changes? [y/n]:".bold());
        io::stdout().flush()?;

        let mut input = String::new();
        io::stdin().read_line(&mut input)?;

        Ok(input.trim().to_lowercase() == "y" || input.trim().to_lowercase() == "yes")
    }

    /// Apply changes to original branch as staged (not committed)
    pub fn approve(&self) -> Result<()> {
        let head = self.repo.head().context("Failed to get HEAD")?;
        let preview_commit = head
            .peel_to_commit()
            .context("Failed to get preview commit")?;

        let original_refname = format!("refs/heads/{}", self.original_branch);
        let original_obj = self
            .repo
            .revparse_single(&original_refname)
            .context("Failed to find original branch")?;

        self.repo
            .checkout_tree(&original_obj, None)
            .context("Failed to checkout original branch")?;

        self.repo
            .set_head(&original_refname)
            .context("Failed to set HEAD to original branch")?;

        let original_commit = self
            .repo
            .find_commit(self.original_head)
            .context("Failed to find original commit")?;

        self.repo
            .reset(original_commit.as_object(), ResetType::Mixed, None)
            .context("Failed to reset to original commit")?;

        let preview_tree = preview_commit
            .tree()
            .context("Failed to get preview tree")?;

        let mut checkout_builder = git2::build::CheckoutBuilder::new();
        checkout_builder.force();

        self.repo
            .checkout_tree(preview_tree.as_object(), Some(&mut checkout_builder))
            .context("Failed to checkout preview tree")?;

        let mut index = self.repo.index().context("Failed to get index")?;
        index
            .add_all([&self.docs_path], IndexAddOption::DEFAULT, None)
            .context("Failed to stage documentation changes")?;
        index.write().context("Failed to write index")?;

        self.delete_preview_branch()?;

        println!(
            "\n✅ Changes staged on '{}'. Review and commit when ready.",
            self.original_branch
        );

        Ok(())
    }

    /// Reject changes and return to original branch
    pub fn reject(&self) -> Result<()> {
        let original_refname = format!("refs/heads/{}", self.original_branch);
        let original_obj = self
            .repo
            .revparse_single(&original_refname)
            .context("Failed to find original branch")?;

        self.repo
            .checkout_tree(&original_obj, None)
            .context("Failed to checkout original branch")?;

        self.repo
            .set_head(&original_refname)
            .context("Failed to set HEAD to original branch")?;

        let original_commit = self
            .repo
            .find_commit(self.original_head)
            .context("Failed to find original commit")?;

        self.repo
            .reset(original_commit.as_object(), ResetType::Hard, None)
            .context("Failed to reset to original state")?;

        self.delete_preview_branch()?;

        println!("\n❌ Changes rejected. Working directory restored.");

        Ok(())
    }

    /// Delete the preview branch
    fn delete_preview_branch(&self) -> Result<()> {
        let mut branch = self
            .repo
            .find_branch(&self.preview_branch, git2::BranchType::Local)
            .context("Failed to find preview branch")?;

        branch.delete().context("Failed to delete preview branch")?;

        Ok(())
    }

    /// Get the preview branch name
    pub fn preview_branch_name(&self) -> &str {
        &self.preview_branch
    }

    /// Get the original branch name
    pub fn original_branch_name(&self) -> &str {
        &self.original_branch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn setup_test_repo() -> (TempDir, Repository) {
        let dir = TempDir::new().unwrap();
        let repo = Repository::init(dir.path()).unwrap();

        // Create initial commit in a scope to avoid borrow issues
        {
            let mut index = repo.index().unwrap();
            let tree_id = index.write_tree().unwrap();
            let tree = repo.find_tree(tree_id).unwrap();
            let sig = Signature::now("test", "test@test.com").unwrap();

            repo.commit(Some("HEAD"), &sig, &sig, "Initial commit", &tree, &[])
                .unwrap();
        }

        (dir, repo)
    }

    #[test]
    fn test_check_status_clean() {
        let (dir, _repo) = setup_test_repo();
        match GitReview::check_status(dir.path()) {
            GitStatus::Clean => {}
            other => panic!("Expected Clean, got {:?}", other),
        }
    }

    #[test]
    fn test_check_status_dirty() {
        let (dir, _repo) = setup_test_repo();
        std::fs::write(dir.path().join("test.txt"), "content").unwrap();

        match GitReview::check_status(dir.path()) {
            GitStatus::Dirty(files) => {
                assert!(files.contains(&"test.txt".to_string()));
            }
            other => panic!("Expected Dirty, got {:?}", other),
        }
    }

    #[test]
    fn test_check_status_not_repo() {
        let dir = TempDir::new().unwrap();
        match GitReview::check_status(dir.path()) {
            GitStatus::NotARepo => {}
            other => panic!("Expected NotARepo, got {:?}", other),
        }
    }

    #[test]
    fn test_change_summary_is_empty() {
        let summary = ChangeSummary::default();
        assert!(summary.is_empty());
        assert_eq!(summary.total_files(), 0);
    }

    #[test]
    fn test_change_summary_total_files() {
        let summary = ChangeSummary {
            files_added: vec!["a.md".to_string()],
            files_modified: vec!["b.md".to_string(), "c.md".to_string()],
            files_deleted: vec![],
            total_insertions: 100,
            total_deletions: 10,
        };
        assert!(!summary.is_empty());
        assert_eq!(summary.total_files(), 3);
    }
}
