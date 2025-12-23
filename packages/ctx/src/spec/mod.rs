//! OpenSpec implementation for spec-driven development workflows.
//!
//! This module provides:
//! - Parsing of markdown spec and change files
//! - Validation of spec structure and content
//! - CLI commands for managing specs and changes
//! - Slash command generation for AI tools (Claude Code, Copilot, Codex)

pub mod cli;
pub mod commands;
pub mod configurators;
pub mod parsers;
pub mod schema;
pub mod templates;
pub mod utils;
pub mod validation;

// Re-export commonly used types
pub use cli::SpecArgs;
pub use schema::{Change, Delta, DeltaOperation, Requirement, Scenario, Spec};
pub use validation::{ValidationIssue, ValidationLevel, ValidationReport, Validator};
