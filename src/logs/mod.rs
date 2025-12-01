//! Log analysis module for root cause analysis across multiple services
//!
//! This module provides:
//! - Format-agnostic log parsing with configurable patterns
//! - Log indexing to Qdrant for semantic search
//! - Multi-service correlation with temporal ordering
//! - Integration with codebase search for root cause analysis

mod models;
mod parser;
mod engine;

pub use models::{LogEntry, LogLevel, LogAnalysis, TimelineEvent, LogReference, Correlation};
pub use parser::LogParser;
pub use engine::LogAnalysisEngine;

