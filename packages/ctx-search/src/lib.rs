//! Search module - semantic search over indexed codebases
//!
//! This module provides search functionality using Swiftide's query pipeline
//! for consistent embedding handling between indexing and querying.

mod hybrid;
mod probe_search;
mod query_analyzer;
mod reasoning;
pub mod rerank;
mod strategy;
mod swiftide_search;
mod synthesizer;

use serde::{Deserialize, Serialize};

// Re-export hybrid search
pub use hybrid::HybridSearch;

// Re-export probe search types (probe is always available as library)
pub use probe_search::{ProbeAstMatch, ProbeCapture, ProbeSearch, ProbeSearchResult};

/// Check if probe search is available (always true with library integration)
pub fn is_probe_available() -> bool {
    true
}

/// Get the probe version
pub fn get_probe_version() -> Option<String> {
    Some(probe_code::version::get_version().to_string())
}

// Re-export strategy types
pub use strategy::{
    classify_query_type, contains_error_patterns, detect_query_intent_heuristic,
    determine_strategy, is_question, CollectionTarget, QueryContext, QuerySource, QueryStrategy,
    QueryType,
};

// Re-export query analyzer types
pub use query_analyzer::{QueryAnalysis, QueryAnalyzer, QueryIntent};

// Re-export synthesizer types
pub use synthesizer::{ResultSynthesizer, SearchSynthesis};

// Re-export SwiftideSearchEngine as the primary search engine
pub use swiftide_search::SwiftideSearchEngine;

// Re-export reasoning pipeline (Phase 3/4)
pub use reasoning::{ReasoningAnswer, ReasoningPipeline, TransformedQuery};

// Re-export reranking service
pub use rerank::{RerankRequest, RerankResult, RerankService};

/// A search result with metadata and score
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub file_path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub language: Option<String>,
    pub content: String,
    pub score: f32,
    /// Content type classification (code, test, docs, config, generated, data)
    #[serde(default)]
    pub content_type: Option<String>,
    /// Containing symbol scope (e.g., function/class name)
    #[serde(default)]
    pub symbol_scope: Option<String>,
    /// Kind of the containing scope (function, method, class, struct, impl, module)
    #[serde(default)]
    pub scope_kind: Option<String>,
    /// Explanation of why this result matched (optional, populated by synthesis)
    #[serde(default)]
    pub match_reason: Option<String>,
    /// Path to rendered page image (for PDF pages with capture_images enabled)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_path: Option<String>,
    /// LLM-generated summary describing what the code does (optional, from indexing)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// Group of search results from the same file
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileGroup {
    /// Path to the file
    pub file_path: String,
    /// Number of chunks from this file
    pub chunk_count: usize,
    /// Combined line range (min start, max end)
    pub line_range: (u32, u32),
    /// Unique symbols found in chunks from this file
    pub symbols_found: Vec<String>,
    /// Indices into the results array
    pub chunk_indices: Vec<usize>,
    /// Primary language of the file
    pub language: Option<String>,
    /// Primary content type
    pub content_type: Option<String>,
}

/// Group search results by file
pub fn group_results_by_file(results: &[SearchResult]) -> Vec<FileGroup> {
    use std::collections::HashMap;

    let mut groups: HashMap<String, FileGroup> = HashMap::new();

    for (idx, result) in results.iter().enumerate() {
        let group = groups
            .entry(result.file_path.clone())
            .or_insert_with(|| FileGroup {
                file_path: result.file_path.clone(),
                chunk_count: 0,
                line_range: (u32::MAX, 0),
                symbols_found: Vec::new(),
                chunk_indices: Vec::new(),
                language: result.language.clone(),
                content_type: result.content_type.clone(),
            });

        group.chunk_count += 1;
        group.line_range.0 = group.line_range.0.min(result.start_line);
        group.line_range.1 = group.line_range.1.max(result.end_line);
        group.chunk_indices.push(idx);

        if let Some(ref scope) = result.symbol_scope {
            if !group.symbols_found.contains(scope) {
                group.symbols_found.push(scope.clone());
            }
        }
    }

    // Sort groups by first appearance (lowest chunk index)
    let mut groups: Vec<FileGroup> = groups.into_values().collect();
    groups.sort_by_key(|g| g.chunk_indices.first().copied().unwrap_or(usize::MAX));

    groups
}

/// Filters for search queries
#[derive(Debug, Clone, Default)]
pub struct SearchFilter {
    /// Filter by content types (code, test, docs, config, generated, data)
    pub content_types: Option<Vec<String>>,
    /// Exclude specific content types
    pub exclude_content_types: Option<Vec<String>>,
    /// Filter by programming languages
    pub languages: Option<Vec<String>>,
    /// Include files matching these glob patterns
    pub file_patterns: Option<Vec<String>>,
    /// Exclude files matching these glob patterns
    pub exclude_patterns: Option<Vec<String>>,
}

impl SearchFilter {
    /// Create a new empty filter
    pub fn new() -> Self {
        Self::default()
    }

    /// Filter to only code content
    pub fn code_only() -> Self {
        Self {
            content_types: Some(vec!["code".to_string()]),
            ..Default::default()
        }
    }

    /// Filter to code and tests
    pub fn code_and_tests() -> Self {
        Self {
            content_types: Some(vec!["code".to_string(), "test".to_string()]),
            ..Default::default()
        }
    }

    /// Filter to documentation only
    pub fn docs_only() -> Self {
        Self {
            content_types: Some(vec!["docs".to_string()]),
            ..Default::default()
        }
    }

    /// Exclude generated/vendor files (default smart behavior)
    pub fn exclude_generated() -> Self {
        Self {
            exclude_content_types: Some(vec!["generated".to_string()]),
            ..Default::default()
        }
    }

    /// Set content types to filter
    pub fn with_content_types(mut self, types: Vec<String>) -> Self {
        self.content_types = Some(types);
        self
    }

    /// Set content types to exclude
    pub fn with_exclude_content_types(mut self, types: Vec<String>) -> Self {
        self.exclude_content_types = Some(types);
        self
    }

    /// Set languages to filter
    pub fn with_languages(mut self, languages: Vec<String>) -> Self {
        self.languages = Some(languages);
        self
    }

    /// Set file patterns to include
    pub fn with_file_patterns(mut self, patterns: Vec<String>) -> Self {
        self.file_patterns = Some(patterns);
        self
    }

    /// Set file patterns to exclude
    pub fn with_exclude_patterns(mut self, patterns: Vec<String>) -> Self {
        self.exclude_patterns = Some(patterns);
        self
    }

    /// Check if a result matches the filter (post-query filtering for patterns)
    pub fn matches_result(&self, result: &SearchResult) -> bool {
        // Check file pattern inclusion
        if let Some(ref patterns) = self.file_patterns {
            let matches_any = patterns.iter().any(|p| glob_matches(p, &result.file_path));
            if !matches_any {
                return false;
            }
        }

        // Check file pattern exclusion
        if let Some(ref patterns) = self.exclude_patterns {
            let matches_any = patterns.iter().any(|p| glob_matches(p, &result.file_path));
            if matches_any {
                return false;
            }
        }

        true
    }

    /// Check if filter is empty (no filtering)
    pub fn is_empty(&self) -> bool {
        self.content_types.is_none()
            && self.exclude_content_types.is_none()
            && self.languages.is_none()
            && self.file_patterns.is_none()
            && self.exclude_patterns.is_none()
    }
}

/// Simple glob pattern matching for file filtering
fn glob_matches(pattern: &str, path: &str) -> bool {
    if pattern.is_empty() {
        return true;
    }

    // Handle simple extension patterns like "*.rs"
    if pattern.starts_with("*.") && !pattern.contains('/') {
        return path.ends_with(&pattern[1..]);
    }

    // Handle patterns with ** wildcards
    if pattern.contains("**") {
        // Split into parts by **
        let parts: Vec<&str> = pattern.split("**").collect();

        // For patterns like "**/test/**" - middle part should exist as dir component
        if parts.len() >= 2 {
            let prefix = parts[0].trim_end_matches('/');
            let suffix = parts.last().unwrap_or(&"").trim_start_matches('/');

            // Check prefix
            let prefix_ok = prefix.is_empty() || path.starts_with(prefix);
            if !prefix_ok {
                return false;
            }

            // Check suffix
            let suffix_ok = if suffix.is_empty() {
                true
            } else if suffix.starts_with("*.") {
                // Handle "**/*.rs" or "src/**/*.rs" pattern
                path.ends_with(&suffix[1..])
            } else if suffix.contains('/') {
                // Suffix has directory component, check if it exists in path
                path.contains(suffix) || path.ends_with(suffix)
            } else {
                // Simple suffix
                path.ends_with(suffix)
                    || path.contains(&format!("/{}/", suffix))
                    || path.contains(&format!("{}/", suffix))
            };

            if !suffix_ok {
                return false;
            }

            // For patterns like "**/test/**" with middle parts, verify they exist
            if parts.len() > 2 {
                for middle in &parts[1..parts.len() - 1] {
                    let m = middle.trim_matches('/');
                    if !m.is_empty() {
                        let middle_exists = path.contains(&format!("/{}/", m))
                            || path.starts_with(&format!("{}/", m))
                            || path.contains(&format!("/{}", m));
                        if !middle_exists {
                            return false;
                        }
                    }
                }
            }

            return true;
        }
    }

    // Simple contains
    path.contains(pattern)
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
        // For PDFs, show "page X" instead of "lines X-X"
        let is_pdf = result.file_path.to_lowercase().ends_with(".pdf");
        let location_str = if is_pdf {
            format!("page {}", result.start_line)
        } else {
            format!("lines {}-{}", result.start_line, result.end_line)
        };

        output.push_str(&format!(
            "{}. {} ({}) [score: {:.3}]\n",
            i + 1,
            result.file_path,
            location_str,
            result.score
        ));

        if let Some(lang) = &result.language {
            output.push_str(&format!("   Language: {}\n", lang));
        }

        // Show LLM-generated summary if available
        if let Some(ref summary) = result.summary {
            output.push_str(&format!("   Summary: {}\n", summary));
        }

        // Show image path for PDF pages
        if let Some(ref img_path) = result.image_path {
            output.push_str(&format!("   Image: {}\n", img_path));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_search_filter_default() {
        let filter = SearchFilter::default();
        assert!(filter.is_empty());
        assert!(filter.content_types.is_none());
        assert!(filter.exclude_content_types.is_none());
    }

    #[test]
    fn test_search_filter_code_only() {
        let filter = SearchFilter::code_only();
        assert!(!filter.is_empty());
        assert_eq!(filter.content_types, Some(vec!["code".to_string()]));
    }

    #[test]
    fn test_search_filter_exclude_generated() {
        let filter = SearchFilter::exclude_generated();
        assert!(!filter.is_empty());
        assert_eq!(
            filter.exclude_content_types,
            Some(vec!["generated".to_string()])
        );
    }

    #[test]
    fn test_search_filter_builder_pattern() {
        let filter = SearchFilter::new()
            .with_content_types(vec!["code".to_string(), "test".to_string()])
            .with_languages(vec!["rust".to_string()])
            .with_exclude_patterns(vec!["**/target/**".to_string()]);

        assert!(!filter.is_empty());
        assert_eq!(
            filter.content_types,
            Some(vec!["code".to_string(), "test".to_string()])
        );
        assert_eq!(filter.languages, Some(vec!["rust".to_string()]));
        assert_eq!(
            filter.exclude_patterns,
            Some(vec!["**/target/**".to_string()])
        );
    }

    #[test]
    fn test_glob_matches_extension() {
        assert!(glob_matches("*.rs", "src/main.rs"));
        assert!(glob_matches("*.rs", "/path/to/file.rs"));
        assert!(!glob_matches("*.rs", "src/main.py"));
        assert!(!glob_matches("*.rs", "src/main.rsx"));
    }

    #[test]
    fn test_glob_matches_double_star() {
        assert!(glob_matches("**/test/**", "src/test/mod.rs"));
        assert!(glob_matches(
            "**/test/**",
            "/project/test/integration/test.rs"
        ));
        assert!(glob_matches("src/**/*.rs", "src/foo/bar.rs"));
        assert!(!glob_matches("**/test/**", "src/main.rs"));
    }

    #[test]
    fn test_glob_matches_contains() {
        assert!(glob_matches("test", "src/test/mod.rs"));
        assert!(glob_matches("test", "test_file.rs"));
        assert!(!glob_matches("test", "src/main.rs"));
    }

    #[test]
    fn test_search_filter_matches_result() {
        let result = SearchResult {
            file_path: "src/main.rs".to_string(),
            start_line: 1,
            end_line: 10,
            language: Some("rust".to_string()),
            content: "fn main() {}".to_string(),
            score: 0.9,
            content_type: Some("code".to_string()),
            symbol_scope: None,
            scope_kind: None,
            match_reason: None,
            image_path: None,
            summary: None,
        };

        // Empty filter matches everything
        let empty_filter = SearchFilter::default();
        assert!(empty_filter.matches_result(&result));

        // Filter with matching pattern
        let pattern_filter = SearchFilter::new().with_file_patterns(vec!["*.rs".to_string()]);
        assert!(pattern_filter.matches_result(&result));

        // Filter with non-matching pattern
        let non_match_filter = SearchFilter::new().with_file_patterns(vec!["*.py".to_string()]);
        assert!(!non_match_filter.matches_result(&result));

        // Filter with exclude pattern
        let exclude_filter =
            SearchFilter::new().with_exclude_patterns(vec!["**/src/**".to_string()]);
        assert!(!exclude_filter.matches_result(&result));
    }

    #[test]
    fn test_group_results_by_file_empty() {
        let results: Vec<SearchResult> = vec![];
        let groups = group_results_by_file(&results);
        assert!(groups.is_empty());
    }

    #[test]
    fn test_group_results_by_file_single_file() {
        let results = vec![
            SearchResult {
                file_path: "src/main.rs".to_string(),
                start_line: 1,
                end_line: 10,
                language: Some("rust".to_string()),
                content: "fn main() {}".to_string(),
                score: 0.9,
                content_type: Some("code".to_string()),
                symbol_scope: Some("main".to_string()),
                scope_kind: Some("function".to_string()),
                match_reason: None,
                image_path: None,
                summary: None,
            },
            SearchResult {
                file_path: "src/main.rs".to_string(),
                start_line: 15,
                end_line: 25,
                language: Some("rust".to_string()),
                content: "fn helper() {}".to_string(),
                score: 0.8,
                content_type: Some("code".to_string()),
                symbol_scope: Some("helper".to_string()),
                scope_kind: Some("function".to_string()),
                match_reason: None,
                image_path: None,
                summary: None,
            },
        ];

        let groups = group_results_by_file(&results);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].file_path, "src/main.rs");
        assert_eq!(groups[0].chunk_count, 2);
        assert_eq!(groups[0].line_range, (1, 25));
        assert_eq!(groups[0].symbols_found, vec!["main", "helper"]);
        assert_eq!(groups[0].chunk_indices, vec![0, 1]);
    }

    #[test]
    fn test_group_results_by_file_multiple_files() {
        let results = vec![
            SearchResult {
                file_path: "src/lib.rs".to_string(),
                start_line: 1,
                end_line: 10,
                language: Some("rust".to_string()),
                content: "mod auth;".to_string(),
                score: 0.95,
                content_type: Some("code".to_string()),
                symbol_scope: None,
                scope_kind: None,
                match_reason: None,
                image_path: None,
                summary: None,
            },
            SearchResult {
                file_path: "src/auth.rs".to_string(),
                start_line: 5,
                end_line: 20,
                language: Some("rust".to_string()),
                content: "fn login() {}".to_string(),
                score: 0.9,
                content_type: Some("code".to_string()),
                symbol_scope: Some("login".to_string()),
                scope_kind: Some("function".to_string()),
                match_reason: None,
                image_path: None,
                summary: None,
            },
            SearchResult {
                file_path: "src/lib.rs".to_string(),
                start_line: 15,
                end_line: 25,
                language: Some("rust".to_string()),
                content: "pub use auth::*;".to_string(),
                score: 0.85,
                content_type: Some("code".to_string()),
                symbol_scope: None,
                scope_kind: None,
                match_reason: None,
                image_path: None,
                summary: None,
            },
        ];

        let groups = group_results_by_file(&results);
        assert_eq!(groups.len(), 2);

        // Groups should be ordered by first appearance
        assert_eq!(groups[0].file_path, "src/lib.rs");
        assert_eq!(groups[0].chunk_count, 2);
        assert_eq!(groups[0].line_range, (1, 25));
        assert_eq!(groups[0].chunk_indices, vec![0, 2]);

        assert_eq!(groups[1].file_path, "src/auth.rs");
        assert_eq!(groups[1].chunk_count, 1);
        assert_eq!(groups[1].symbols_found, vec!["login"]);
    }
}
