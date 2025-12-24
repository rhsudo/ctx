//! Probe search wrapper - lexical BM25 search and AST pattern matching
//!
//! This module provides a high-level interface to the probe_code library for:
//! - Lexical (BM25) search for keyword-based code search
//! - AST pattern matching using tree-sitter queries

use anyhow::{Context, Result};
use probe_code::{
    query::{perform_query, QueryOptions},
    search::{perform_probe, SearchOptions},
    AstMatch, SearchResult as ProbeResult,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A lexical search result from probe
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeSearchResult {
    pub file: String,
    pub lines: String,
    pub node_type: Option<String>,
    pub code: String,
    pub score: f64,
    pub rank: usize,
}

/// An AST pattern match result from probe (public API)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeAstMatch {
    pub file: String,
    pub lines: String,
    pub pattern: String,
    pub code: String,
    pub captures: Vec<ProbeCapture>,
}

/// A capture from an AST pattern match
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeCapture {
    pub name: String,
    pub text: String,
}

/// Probe search engine for lexical and AST queries
#[derive(Debug, Clone)]
pub struct ProbeSearch {
    root_path: PathBuf,
}

impl ProbeSearch {
    /// Create a new probe search instance for the given root path
    pub fn new(root_path: impl AsRef<Path>) -> Self {
        Self {
            root_path: root_path.as_ref().to_path_buf(),
        }
    }

    /// Check if probe is available (always true with library integration)
    pub fn is_available(&self) -> bool {
        true
    }

    /// Get the probe version
    pub fn version(&self) -> Option<String> {
        Some(probe_code::version::get_version().to_string())
    }

    /// Perform a lexical (BM25) search
    ///
    /// # Arguments
    /// * `query` - The search query
    /// * `limit` - Maximum number of results (default: 10)
    /// * `file_pattern` - Optional file pattern filter (e.g., "*.rs")
    pub async fn lexical_search(
        &self,
        query: &str,
        limit: usize,
        _file_pattern: Option<&str>,
    ) -> Result<Vec<ProbeSearchResult>> {
        let root_path = self.root_path.clone();
        let query = query.to_string();

        // Run probe search in a blocking task since it's CPU-bound
        let results = tokio::task::spawn_blocking(move || {
            let queries = vec![query];
            let options = SearchOptions {
                path: root_path.as_path(),
                queries: &queries,
                files_only: false,
                custom_ignores: &[],
                exclude_filenames: false,
                reranker: "bm25",
                frequency_search: true,
                exact: false,
                language: None,
                max_results: Some(limit),
                max_bytes: None,
                max_tokens: Some(100_000),
                allow_tests: false,
                no_merge: false,
                merge_threshold: None,
                dry_run: false,
                session: None,
                timeout: 30,
                question: None,
                no_gitignore: false,
            };

            perform_probe(&options)
        })
        .await
        .context("Failed to spawn blocking task")?
        .context("Probe search failed")?;

        // Convert probe results to our result type
        let converted: Vec<ProbeSearchResult> = results
            .results
            .into_iter()
            .enumerate()
            .map(|(rank, r)| convert_probe_result(r, rank))
            .collect();

        Ok(converted)
    }

    /// Perform an AST pattern query
    ///
    /// # Arguments
    /// * `pattern` - The tree-sitter query pattern
    /// * `language` - The language to search (e.g., "rust", "python", "typescript")
    /// * `limit` - Maximum number of results (default: 10)
    pub async fn ast_query(
        &self,
        pattern: &str,
        language: &str,
        limit: usize,
    ) -> Result<Vec<ProbeAstMatch>> {
        let root_path = self.root_path.clone();
        let pattern_owned = pattern.to_string();
        let pattern_for_result = pattern.to_string();
        let language = language.to_string();

        // Run query in a blocking task since it's CPU-bound
        let matches = tokio::task::spawn_blocking(move || {
            let options = QueryOptions {
                path: root_path.as_path(),
                pattern: &pattern_owned,
                language: Some(&language),
                ignore: &[],
                allow_tests: false,
                max_results: Some(limit),
                format: "json",
                no_gitignore: false,
            };

            perform_query(&options)
        })
        .await
        .context("Failed to spawn blocking task")?
        .context("Probe query failed")?;

        // Convert to our AST match type
        let converted: Vec<ProbeAstMatch> = matches
            .into_iter()
            .map(|m| convert_ast_match(m, &pattern_for_result))
            .collect();

        Ok(converted)
    }

    /// Find all function definitions matching a name pattern
    ///
    /// This is a convenience method that constructs the appropriate AST query
    /// Note: name_pattern is ignored for now as probe/ast-grep doesn't support regex in patterns
    pub async fn find_functions(
        &self,
        _name_pattern: &str,
        language: &str,
        limit: usize,
    ) -> Result<Vec<ProbeAstMatch>> {
        let pattern = match language {
            "rust" => "fn $NAME($$$PARAMS) $$$",
            "python" => "def $NAME($$$PARAMS): $$$BODY",
            "typescript" | "javascript" => "function $NAME($$$PARAMS) { $$$BODY }",
            "go" => "func $NAME($$$PARAMS) $$$",
            _ => {
                anyhow::bail!("Unsupported language for function search: {}", language);
            }
        };

        self.ast_query(pattern, language, limit).await
    }

    /// Find all struct/class definitions matching a name pattern
    /// Note: name_pattern is ignored for now as probe/ast-grep doesn't support regex in patterns
    pub async fn find_types(
        &self,
        _name_pattern: &str,
        language: &str,
        limit: usize,
    ) -> Result<Vec<ProbeAstMatch>> {
        let pattern = match language {
            "rust" => "struct $NAME $$$",
            "python" => "class $NAME($$$BASES): $$$BODY",
            "typescript" | "javascript" => "class $NAME $$$",
            "go" => "type $NAME struct { $$$FIELDS }",
            _ => {
                anyhow::bail!("Unsupported language for type search: {}", language);
            }
        };

        self.ast_query(pattern, language, limit).await
    }

    /// Find all call expressions matching a function name pattern
    pub async fn find_calls(
        &self,
        function_pattern: &str,
        language: &str,
        limit: usize,
    ) -> Result<Vec<ProbeAstMatch>> {
        let pattern = match language {
            "rust" => format!(
                r#"(call_expression function: (identifier) @name (#match? @name "{}")) @call"#,
                function_pattern
            ),
            "python" => format!(
                r#"(call function: (identifier) @name (#match? @name "{}")) @call"#,
                function_pattern
            ),
            "typescript" | "javascript" => format!(
                r#"(call_expression function: (identifier) @name (#match? @name "{}")) @call"#,
                function_pattern
            ),
            "go" => format!(
                r#"(call_expression function: (identifier) @name (#match? @name "{}")) @call"#,
                function_pattern
            ),
            _ => {
                anyhow::bail!("Unsupported language for call search: {}", language);
            }
        };

        self.ast_query(&pattern, language, limit).await
    }
}

/// Convert a probe_code SearchResult to our ProbeSearchResult
fn convert_probe_result(result: ProbeResult, rank: usize) -> ProbeSearchResult {
    // ProbeResult has: file, lines: (usize, usize), node_type: String, code, score: Option<f64>
    let lines = format!("{}-{}", result.lines.0, result.lines.1);

    ProbeSearchResult {
        file: result.file,
        lines,
        node_type: Some(result.node_type),
        code: result.code,
        score: result.score.unwrap_or(0.0),
        rank,
    }
}

/// Convert a probe_code AstMatch to our ProbeAstMatch
fn convert_ast_match(result: AstMatch, pattern: &str) -> ProbeAstMatch {
    // AstMatch has: file_path: PathBuf, line_start, line_end, column_start, column_end, matched_text
    let lines = format!("{}-{}", result.line_start, result.line_end);

    ProbeAstMatch {
        file: result.file_path.to_string_lossy().to_string(),
        lines,
        pattern: pattern.to_string(),
        code: result.matched_text,
        captures: vec![], // Probe doesn't currently expose captures
    }
}

/// Convert probe search results to the standard SearchResult format
impl ProbeSearchResult {
    pub fn to_search_result(&self) -> super::SearchResult {
        let (start_line, end_line) = parse_line_range(&self.lines);

        super::SearchResult {
            file_path: self.file.clone(),
            start_line,
            end_line,
            language: detect_language_from_path(&self.file),
            content: self.code.clone(),
            score: self.score as f32,
            content_type: Some("code".to_string()),
            symbol_scope: None,
            scope_kind: self.node_type.clone(),
            match_reason: Some(format!("BM25 lexical match (rank {})", self.rank)),
            image_path: None,
            summary: None, // Probe results don't have summaries (not from vector store)
        }
    }
}

impl ProbeAstMatch {
    pub fn to_search_result(&self, score: f32) -> super::SearchResult {
        let (start_line, end_line) = parse_line_range(&self.lines);

        super::SearchResult {
            file_path: self.file.clone(),
            start_line,
            end_line,
            language: detect_language_from_path(&self.file),
            content: self.code.clone(),
            score,
            content_type: Some("code".to_string()),
            symbol_scope: self.captures.first().map(|c| c.text.clone()),
            scope_kind: Some("ast_match".to_string()),
            match_reason: Some(format!("AST pattern: {}", self.pattern)),
            image_path: None,
            summary: None, // AST matches don't have summaries (not from vector store)
        }
    }
}

fn parse_line_range(lines: &str) -> (u32, u32) {
    if let Some((start, end)) = lines.split_once('-') {
        let start: u32 = start.parse().unwrap_or(1);
        let end: u32 = end.parse().unwrap_or(start);
        (start, end)
    } else {
        let line: u32 = lines.parse().unwrap_or(1);
        (line, line)
    }
}

fn detect_language_from_path(path: &str) -> Option<String> {
    let ext = Path::new(path).extension()?.to_str()?;
    let lang = match ext {
        "rs" => "rust",
        "py" => "python",
        "ts" => "typescript",
        "tsx" => "typescript",
        "js" => "javascript",
        "jsx" => "javascript",
        "go" => "go",
        "java" => "java",
        "c" | "h" => "c",
        "cpp" | "hpp" | "cc" | "cxx" => "cpp",
        "rb" => "ruby",
        "php" => "php",
        "swift" => "swift",
        "kt" | "kts" => "kotlin",
        "scala" => "scala",
        "cs" => "csharp",
        "lua" => "lua",
        "sh" | "bash" => "bash",
        "md" => "markdown",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "json" => "json",
        _ => return None,
    };
    Some(lang.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_line_range_single() {
        assert_eq!(parse_line_range("42"), (42, 42));
    }

    #[test]
    fn test_parse_line_range_range() {
        assert_eq!(parse_line_range("10-25"), (10, 25));
    }

    #[test]
    fn test_detect_language() {
        assert_eq!(
            detect_language_from_path("src/main.rs"),
            Some("rust".to_string())
        );
        assert_eq!(
            detect_language_from_path("app.py"),
            Some("python".to_string())
        );
        assert_eq!(
            detect_language_from_path("index.ts"),
            Some("typescript".to_string())
        );
        assert_eq!(detect_language_from_path("unknown.xyz"), None);
    }

    #[test]
    fn test_probe_search_new() {
        let search = ProbeSearch::new("/tmp/test");
        assert_eq!(search.root_path, PathBuf::from("/tmp/test"));
    }

    #[test]
    fn test_probe_always_available() {
        let search = ProbeSearch::new("/tmp/test");
        assert!(search.is_available());
    }

    #[test]
    fn test_probe_has_version() {
        let search = ProbeSearch::new("/tmp/test");
        assert!(search.version().is_some());
    }
}
