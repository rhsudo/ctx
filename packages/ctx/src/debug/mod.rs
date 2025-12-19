//! Debug tool for root cause analysis of codebase issues
//!
//! This module provides functionality for analyzing error messages, stack traces,
//! and symptom descriptions to identify root causes in the codebase.

mod engine;
mod error_parser;

pub use engine::{DebugAnalysis, DebugEngine, InvestigationStep, LikelyCause};
pub use error_parser::{ErrorParser, ErrorType, ParsedError};
