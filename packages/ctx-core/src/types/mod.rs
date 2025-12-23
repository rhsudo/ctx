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

/// A code reference supporting an answer
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeReference {
    pub file_path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

impl CodeReference {
    /// Create from search result fields
    pub fn from_search_result(
        file_path: String,
        start_line: u32,
        end_line: u32,
        content: String,
        language: Option<String>,
    ) -> Self {
        Self {
            file_path,
            start_line,
            end_line,
            content,
            language,
        }
    }
}
