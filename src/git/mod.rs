//! Git integration module for diff-aware code intelligence
//!
//! This module provides:
//! - Repository operations (open, status)
//! - Diff analysis (changed files, changed lines)
//! - Blame information (commit history for lines)
//! - Impact analysis based on file changes

mod blame;
mod diff;
mod impact;
mod repo;

pub use blame::{BlameEntry, BlameInfo};
pub use diff::{
    ChangeType, ChangedFile, ChangedLine, DiffAnalysis, DiffSummary, LineChange, LineChangeType,
};
pub use impact::{
    analyze_diff_impact, analyze_file_impact, FileImpact, FileImpactAnalysis, RiskLevel,
};
pub use repo::{CommitInfo, GitRepo, GitStatus};
