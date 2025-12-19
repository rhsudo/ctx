//! Shared type definitions for ctx
//!
//! This module contains common types used across all ctx packages.

use serde::{Deserialize, Serialize};

/// Content type classification
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ContentType {
    Code,
    Documentation,
    Test,
    Configuration,
    Other,
}

/// Search result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub file_path: String,
    pub content: String,
    pub score: f32,
    pub metadata: serde_json::Value,
}

/// Indexing summary
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexingSummary {
    pub files_processed: usize,
    pub chunks_created: usize,
    pub errors: Vec<String>,
}
