//! ctx-git: Git plugin for ctx
//!
//! This library provides git-aware code intelligence features:
//! - Diff analysis to find code affected by changes
//! - Blame search to find commits matching patterns
//! - Change impact analysis combining git and symbol information
//!
//! # Example
//!
//! ```no_run
//! use ctx_git::GitRepo;
//! use std::path::Path;
//!
//! # fn example() -> anyhow::Result<()> {
//! // Open a repository
//! let repo = GitRepo::open(Path::new("."))?;
//!
//! // Analyze changes
//! let analysis = repo.diff_analyze("HEAD~5", "HEAD")?;
//! println!("Changed {} files", analysis.changed_files.len());
//! # Ok(())
//! # }
//! ```

mod blame;
mod diff;
mod impact;
mod repo;

pub mod commands;

pub use blame::{BlameEntry, BlameInfo};
pub use diff::{
    ChangeType, ChangedFile, ChangedLine, DiffAnalysis, DiffSummary, LineChange, LineChangeType,
};
pub use impact::{
    analyze_diff_impact, analyze_file_impact, FileImpact, FileImpactAnalysis, RiskLevel,
};
pub use repo::{CommitInfo, GitRepo, GitStatus};
