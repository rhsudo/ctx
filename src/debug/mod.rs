//! Debug tool for root cause analysis of codebase issues
//!
//! This module provides functionality for analyzing error messages, stack traces,
//! and symptom descriptions to identify root causes in the codebase.

mod error_parser;
mod engine;

pub use engine::{DebugEngine, DebugAnalysis, LikelyCause, InvestigationStep};
pub use error_parser::{ErrorParser, ParsedError, ErrorType};

