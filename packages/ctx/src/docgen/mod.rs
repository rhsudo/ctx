//! Documentation generation module for AI-powered mdbook creation
//!
//! This module provides:
//! - Agentic documentation generation from indexed codebases
//! - mdbook scaffolding and structure management
//! - Codebase structure analysis for documentation planning
//! - Iterative enhancement of existing documentation
//! - Progress tracking with console output
//! - Git review workflow for safe change approval

mod analyzer;
mod engine;
mod git_review;
mod mdbook;
mod progress;

pub use analyzer::{CodebaseAnalyzer, CodebaseStructure, ItemKind, ModuleInfo, PublicItem};
pub use engine::{
    DocgenEngine, DocgenPlan, DocgenResult, EnhancedSection, GeneratedSection, SectionAction,
    SectionPlan, SectionType,
};
pub use git_review::{ChangeSummary, GitReview, GitStatus};
pub use mdbook::{Chapter, MdbookProject};
pub use progress::{DocgenProgress, ProgressEvent};
