//! Log analysis module for root cause analysis across multiple services
//!
//! This module provides:
//! - Format-agnostic log parsing with configurable patterns
//! - Log indexing to Qdrant for semantic search
//! - Multi-service correlation with temporal ordering
//! - Integration with codebase search for root cause analysis

mod engine;
mod models;
mod parser;

pub use engine::LogAnalysisEngine;
pub use models::{Correlation, LogAnalysis, LogEntry, LogLevel, LogReference, TimelineEvent};
pub use parser::LogParser;
