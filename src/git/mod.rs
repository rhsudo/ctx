//! Git integration module for diff-aware code intelligence
//!
//! This module provides:
//! - Repository operations (open, status)
//! - Diff analysis (changed files, changed lines)
//! - Blame information (commit history for lines)
//! - Impact analysis based on file changes

mod repo;
mod diff;
mod blame;
mod impact;

pub use repo::{GitRepo, GitStatus, CommitInfo};
pub use diff::{ChangedFile, ChangedLine, DiffAnalysis, LineChange, ChangeType, LineChangeType, DiffSummary};
pub use blame::{BlameInfo, BlameEntry};
pub use impact::{FileImpact, FileImpactAnalysis, RiskLevel, analyze_file_impact, analyze_diff_impact};
