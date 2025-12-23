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
//! use ctx_git::commands;
//!
//! # async fn example() -> anyhow::Result<()> {
//! // Analyze a diff range
//! let analysis = commands::analyze_diff("HEAD~5..HEAD", "my-project").await?;
//!
//! // Search blame for a pattern (sync function)
//! let results = commands::search_blame("fix auth", None, 20)?;
//! # Ok(())
//! # }
//! ```

pub mod commands;

// Re-export git types from ctx for convenience
pub use ctx::git::{
    BlameEntry, BlameInfo, ChangeType, ChangedFile, ChangedLine, CommitInfo, DiffAnalysis,
    DiffSummary, FileImpact, FileImpactAnalysis, GitRepo, GitStatus, LineChange, LineChangeType,
    RiskLevel,
};
