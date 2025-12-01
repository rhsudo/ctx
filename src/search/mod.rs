//! Search module - semantic search over indexed codebases
//!
//! This module provides search functionality using Swiftide's query pipeline
//! for consistent embedding handling between indexing and querying.

mod reasoning;
mod strategy;
mod swiftide_search;

use serde::{Deserialize, Serialize};

// Re-export strategy types
pub use strategy::{
    CollectionTarget, QueryContext, QuerySource, QueryStrategy, QueryType,
    classify_query_type, contains_error_patterns, determine_strategy, is_question,
};

// Re-export SwiftideSearchEngine as the primary search engine
pub use swiftide_search::SwiftideSearchEngine;

// Re-export reasoning pipeline (Phase 3/4)
pub use reasoning::{ReasoningAnswer, ReasoningPipeline, TransformedQuery};

/// A search result with metadata and score
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub file_path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub language: Option<String>,
    pub content: String,
    pub score: f32,
}

/// A search result with its source collection
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiSearchResult {
    pub collection: String,
    pub result: SearchResult,
}

/// Type of indexed collection
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CollectionType {
    Code,
    Logs,
    Docs,
}

/// Information about an indexed collection
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionInfo {
    pub name: String,
    pub index_name: String,
    pub collection_type: CollectionType,
}

/// File content with line range metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileContent {
    /// The file content (full or partial based on line range)
    pub content: String,
    /// Total number of lines in the file
    pub total_lines: u32,
    /// Start line of returned content (1-based, inclusive)
    pub start_line: u32,
    /// End line of returned content (1-based, inclusive)
    pub end_line: u32,
}

/// Format search results for display
pub fn format_results(results: &[SearchResult]) -> String {
    let mut output = String::new();

    for (i, result) in results.iter().enumerate() {
        output.push_str(&format!(
            "{}. {} (lines {}-{}) [score: {:.3}]\n",
            i + 1,
            result.file_path,
            result.start_line,
            result.end_line,
            result.score
        ));

        if let Some(lang) = &result.language {
            output.push_str(&format!("   Language: {}\n", lang));
        }

        output.push_str("   ───────────────────────────────────────\n");

        // Indent content
        for line in result.content.lines().take(10) {
            output.push_str(&format!("   {}\n", line));
        }

        if result.content.lines().count() > 10 {
            output.push_str("   ... (truncated)\n");
        }

        output.push('\n');
    }

    output
}

// Type alias for backwards compatibility
pub type SearchEngine = SwiftideSearchEngine;

