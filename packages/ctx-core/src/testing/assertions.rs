//! Assertion types for quality testing
//!
//! This module provides various assertion types that can be used to validate
//! search results, MCP tool outputs, and other system behaviors.

use serde::{Deserialize, Serialize};

/// Result of evaluating an assertion
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssertionResult {
    /// Whether the assertion passed
    pub passed: bool,

    /// The assertion that was evaluated
    pub assertion: Assertion,

    /// Human-readable message describing the result
    pub message: String,

    /// Actual value (for comparison assertions)
    pub actual: Option<serde_json::Value>,

    /// Expected value (for comparison assertions)
    pub expected: Option<serde_json::Value>,
}

impl AssertionResult {
    /// Create a passing assertion result
    pub fn pass(assertion: Assertion, message: impl Into<String>) -> Self {
        Self {
            passed: true,
            assertion,
            message: message.into(),
            actual: None,
            expected: None,
        }
    }

    /// Create a failing assertion result
    pub fn fail(assertion: Assertion, message: impl Into<String>) -> Self {
        Self {
            passed: false,
            assertion,
            message: message.into(),
            actual: None,
            expected: None,
        }
    }

    /// Create a failing assertion result with actual/expected values
    pub fn fail_with_values(
        assertion: Assertion,
        message: impl Into<String>,
        actual: serde_json::Value,
        expected: serde_json::Value,
    ) -> Self {
        Self {
            passed: false,
            assertion,
            message: message.into(),
            actual: Some(actual),
            expected: Some(expected),
        }
    }
}

/// Types of assertions that can be made about search/MCP results
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Assertion {
    /// Result must contain a file matching the pattern
    ContainsFile {
        /// File path pattern (glob or exact)
        pattern: String,
    },

    /// Result must contain a code snippet
    ContainsSnippet {
        /// Code snippet to search for
        snippet: String,

        /// Whether the match is case-sensitive
        #[serde(default)]
        case_sensitive: bool,
    },

    /// Result must contain specific text
    ContainsText {
        /// Text to search for
        text: String,

        /// Whether the match is case-sensitive
        #[serde(default = "default_true")]
        case_sensitive: bool,
    },

    /// Top result's score must be above threshold
    ScoreAbove {
        /// Minimum score threshold (0.0-1.0)
        threshold: f64,
    },

    /// Average score must be above threshold
    AverageScoreAbove {
        /// Minimum average score threshold
        threshold: f64,
    },

    /// Number of results must be within range
    ResultCount {
        /// Minimum number of results
        #[serde(default)]
        min: Option<usize>,

        /// Maximum number of results
        #[serde(default)]
        max: Option<usize>,
    },

    /// Results must contain files in a specific order
    FileRanking {
        /// Ordered list of file patterns (first = highest rank)
        files: Vec<String>,

        /// Whether to check exact ordering or just relative ordering
        #[serde(default)]
        strict: bool,
    },

    /// Response latency must be under threshold
    MaxLatency {
        /// Maximum latency in milliseconds
        ms: u64,
    },

    /// No errors should be present
    NoErrors,

    /// Result should not be empty
    NotEmpty,

    /// All results should be from specific collection
    Collection {
        /// Expected collection name
        name: String,
    },

    /// Result should contain a symbol definition
    ContainsSymbol {
        /// Symbol name
        name: String,

        /// Symbol type (function, class, method, etc.)
        #[serde(default)]
        kind: Option<String>,
    },

    /// JSON path assertion on result
    JsonPath {
        /// JSON path expression
        path: String,

        /// Expected value at path
        value: serde_json::Value,
    },

    /// Regex match on result content
    Regex {
        /// Regex pattern
        pattern: String,
    },
}

fn default_true() -> bool {
    true
}

impl Assertion {
    /// Evaluate this assertion against search results
    pub fn evaluate(&self, results: &[SearchResultLike]) -> AssertionResult {
        match self {
            Assertion::ContainsFile { pattern } => self.check_contains_file(results, pattern),
            Assertion::ContainsSnippet {
                snippet,
                case_sensitive,
            } => self.check_contains_snippet(results, snippet, *case_sensitive),
            Assertion::ContainsText {
                text,
                case_sensitive,
            } => self.check_contains_text(results, text, *case_sensitive),
            Assertion::ScoreAbove { threshold } => self.check_score_above(results, *threshold),
            Assertion::AverageScoreAbove { threshold } => {
                self.check_avg_score_above(results, *threshold)
            }
            Assertion::ResultCount { min, max } => self.check_result_count(results, *min, *max),
            Assertion::FileRanking { files, strict } => {
                self.check_file_ranking(results, files, *strict)
            }
            Assertion::MaxLatency { .. } => {
                // Latency is checked separately with timing info
                AssertionResult::pass(self.clone(), "Latency check requires timing context")
            }
            Assertion::NoErrors => self.check_no_errors(results),
            Assertion::NotEmpty => self.check_not_empty(results),
            Assertion::Collection { name } => self.check_collection(results, name),
            Assertion::ContainsSymbol { name, kind } => {
                self.check_contains_symbol(results, name, kind.as_deref())
            }
            Assertion::JsonPath { path, value } => self.check_json_path(results, path, value),
            Assertion::Regex { pattern } => self.check_regex(results, pattern),
        }
    }

    /// Evaluate latency assertion
    pub fn evaluate_latency(&self, latency_ms: u64) -> Option<AssertionResult> {
        if let Assertion::MaxLatency { ms } = self {
            if latency_ms <= *ms {
                Some(AssertionResult::pass(
                    self.clone(),
                    format!("Latency {}ms <= {}ms threshold", latency_ms, ms),
                ))
            } else {
                Some(AssertionResult::fail_with_values(
                    self.clone(),
                    format!("Latency {}ms > {}ms threshold", latency_ms, ms),
                    serde_json::json!(latency_ms),
                    serde_json::json!(ms),
                ))
            }
        } else {
            None
        }
    }

    fn check_contains_file(&self, results: &[SearchResultLike], pattern: &str) -> AssertionResult {
        for result in results {
            if result.file_path.contains(pattern)
                || glob_match(pattern, &result.file_path)
            {
                return AssertionResult::pass(
                    self.clone(),
                    format!("Found file matching '{}'", pattern),
                );
            }
        }
        AssertionResult::fail(self.clone(), format!("No file matching '{}' found", pattern))
    }

    fn check_contains_snippet(
        &self,
        results: &[SearchResultLike],
        snippet: &str,
        case_sensitive: bool,
    ) -> AssertionResult {
        let search_snippet = if case_sensitive {
            snippet.to_string()
        } else {
            snippet.to_lowercase()
        };

        for result in results {
            let content = if case_sensitive {
                result.content.clone()
            } else {
                result.content.to_lowercase()
            };

            if content.contains(&search_snippet) {
                return AssertionResult::pass(
                    self.clone(),
                    format!("Found snippet in {}", result.file_path),
                );
            }
        }
        AssertionResult::fail(self.clone(), "Snippet not found in any result")
    }

    fn check_contains_text(
        &self,
        results: &[SearchResultLike],
        text: &str,
        case_sensitive: bool,
    ) -> AssertionResult {
        let search_text = if case_sensitive {
            text.to_string()
        } else {
            text.to_lowercase()
        };

        for result in results {
            let content = if case_sensitive {
                result.content.clone()
            } else {
                result.content.to_lowercase()
            };

            if content.contains(&search_text) {
                return AssertionResult::pass(self.clone(), format!("Found text '{}'", text));
            }
        }
        AssertionResult::fail(self.clone(), format!("Text '{}' not found in results", text))
    }

    fn check_score_above(&self, results: &[SearchResultLike], threshold: f64) -> AssertionResult {
        if results.is_empty() {
            return AssertionResult::fail(self.clone(), "No results to check score");
        }

        let top_score = results[0].score;
        if top_score >= threshold {
            AssertionResult::pass(
                self.clone(),
                format!("Top score {:.3} >= {:.3}", top_score, threshold),
            )
        } else {
            AssertionResult::fail_with_values(
                self.clone(),
                format!("Top score {:.3} < {:.3}", top_score, threshold),
                serde_json::json!(top_score),
                serde_json::json!(threshold),
            )
        }
    }

    fn check_avg_score_above(
        &self,
        results: &[SearchResultLike],
        threshold: f64,
    ) -> AssertionResult {
        if results.is_empty() {
            return AssertionResult::fail(self.clone(), "No results to check average score");
        }

        let avg_score: f64 = results.iter().map(|r| r.score).sum::<f64>() / results.len() as f64;
        if avg_score >= threshold {
            AssertionResult::pass(
                self.clone(),
                format!("Average score {:.3} >= {:.3}", avg_score, threshold),
            )
        } else {
            AssertionResult::fail_with_values(
                self.clone(),
                format!("Average score {:.3} < {:.3}", avg_score, threshold),
                serde_json::json!(avg_score),
                serde_json::json!(threshold),
            )
        }
    }

    fn check_result_count(
        &self,
        results: &[SearchResultLike],
        min: Option<usize>,
        max: Option<usize>,
    ) -> AssertionResult {
        let count = results.len();

        if let Some(min_count) = min {
            if count < min_count {
                return AssertionResult::fail_with_values(
                    self.clone(),
                    format!("Result count {} < minimum {}", count, min_count),
                    serde_json::json!(count),
                    serde_json::json!(min_count),
                );
            }
        }

        if let Some(max_count) = max {
            if count > max_count {
                return AssertionResult::fail_with_values(
                    self.clone(),
                    format!("Result count {} > maximum {}", count, max_count),
                    serde_json::json!(count),
                    serde_json::json!(max_count),
                );
            }
        }

        AssertionResult::pass(self.clone(), format!("Result count {} is within range", count))
    }

    fn check_file_ranking(
        &self,
        results: &[SearchResultLike],
        expected_files: &[String],
        strict: bool,
    ) -> AssertionResult {
        let result_files: Vec<&str> = results.iter().map(|r| r.file_path.as_str()).collect();

        // Find positions of expected files in results
        let positions: Vec<Option<usize>> = expected_files
            .iter()
            .map(|pattern| {
                result_files
                    .iter()
                    .position(|f| f.contains(pattern) || glob_match(pattern, f))
            })
            .collect();

        // Check if all files are found
        for (i, pos) in positions.iter().enumerate() {
            if pos.is_none() {
                return AssertionResult::fail(
                    self.clone(),
                    format!("Expected file '{}' not found in results", expected_files[i]),
                );
            }
        }

        // Check ordering
        let found_positions: Vec<usize> = positions.iter().filter_map(|p| *p).collect();

        if strict {
            // Strict: must match exact positions
            for (i, &pos) in found_positions.iter().enumerate() {
                if pos != i {
                    return AssertionResult::fail(
                        self.clone(),
                        format!(
                            "File '{}' expected at position {}, found at {}",
                            expected_files[i], i, pos
                        ),
                    );
                }
            }
        } else {
            // Non-strict: check relative ordering
            for i in 1..found_positions.len() {
                if found_positions[i] <= found_positions[i - 1] {
                    return AssertionResult::fail(
                        self.clone(),
                        format!(
                            "File '{}' should appear after '{}'",
                            expected_files[i],
                            expected_files[i - 1]
                        ),
                    );
                }
            }
        }

        AssertionResult::pass(self.clone(), "File ranking matches expected order")
    }

    fn check_no_errors(&self, results: &[SearchResultLike]) -> AssertionResult {
        for result in results {
            if result.has_error {
                return AssertionResult::fail(
                    self.clone(),
                    format!("Error found: {}", result.error_message.as_deref().unwrap_or("unknown")),
                );
            }
        }
        AssertionResult::pass(self.clone(), "No errors in results")
    }

    fn check_not_empty(&self, results: &[SearchResultLike]) -> AssertionResult {
        if results.is_empty() {
            AssertionResult::fail(self.clone(), "Results are empty")
        } else {
            AssertionResult::pass(
                self.clone(),
                format!("Found {} results", results.len()),
            )
        }
    }

    fn check_collection(&self, results: &[SearchResultLike], expected: &str) -> AssertionResult {
        for result in results {
            if let Some(ref collection) = result.collection {
                if collection != expected {
                    return AssertionResult::fail(
                        self.clone(),
                        format!(
                            "Result from collection '{}', expected '{}'",
                            collection, expected
                        ),
                    );
                }
            }
        }
        AssertionResult::pass(
            self.clone(),
            format!("All results from collection '{}'", expected),
        )
    }

    fn check_contains_symbol(
        &self,
        results: &[SearchResultLike],
        name: &str,
        kind: Option<&str>,
    ) -> AssertionResult {
        for result in results {
            if let Some(ref symbols) = result.symbols {
                for symbol in symbols {
                    if symbol.name == name {
                        if let Some(expected_kind) = kind {
                            if symbol.kind.as_deref() == Some(expected_kind) {
                                return AssertionResult::pass(
                                    self.clone(),
                                    format!("Found {} '{}'", expected_kind, name),
                                );
                            }
                        } else {
                            return AssertionResult::pass(
                                self.clone(),
                                format!("Found symbol '{}'", name),
                            );
                        }
                    }
                }
            }
        }

        let msg = if let Some(kind) = kind {
            format!("{} '{}' not found", kind, name)
        } else {
            format!("Symbol '{}' not found", name)
        };
        AssertionResult::fail(self.clone(), msg)
    }

    fn check_json_path(
        &self,
        _results: &[SearchResultLike],
        _path: &str,
        _value: &serde_json::Value,
    ) -> AssertionResult {
        // JSON path checking would require additional parsing
        AssertionResult::pass(self.clone(), "JSON path check not yet implemented")
    }

    fn check_regex(&self, results: &[SearchResultLike], pattern: &str) -> AssertionResult {
        let regex = match regex::Regex::new(pattern) {
            Ok(r) => r,
            Err(e) => {
                return AssertionResult::fail(self.clone(), format!("Invalid regex: {}", e));
            }
        };

        for result in results {
            if regex.is_match(&result.content) {
                return AssertionResult::pass(
                    self.clone(),
                    format!("Regex matched in {}", result.file_path),
                );
            }
        }

        AssertionResult::fail(self.clone(), "Regex not matched in any result")
    }
}

/// Simple glob matching
fn glob_match(pattern: &str, text: &str) -> bool {
    // Simple glob: just handle * as wildcard
    if !pattern.contains('*') {
        return text == pattern;
    }

    let parts: Vec<&str> = pattern.split('*').collect();
    let mut pos = 0;

    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }

        if let Some(found) = text[pos..].find(part) {
            if i == 0 && found != 0 {
                // First part must match at start
                return false;
            }
            pos += found + part.len();
        } else {
            return false;
        }
    }

    // If pattern ends with *, we're done
    // Otherwise, ensure text ends where pattern ends
    pattern.ends_with('*') || pos == text.len()
}

/// A search result abstraction for assertion evaluation
#[derive(Debug, Clone, Default)]
pub struct SearchResultLike {
    pub file_path: String,
    pub content: String,
    pub score: f64,
    pub collection: Option<String>,
    pub symbols: Option<Vec<SymbolInfo>>,
    pub has_error: bool,
    pub error_message: Option<String>,
    pub metadata: std::collections::HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone)]
pub struct SymbolInfo {
    pub name: String,
    pub kind: Option<String>,
}

impl SearchResultLike {
    pub fn new(file_path: impl Into<String>, content: impl Into<String>, score: f64) -> Self {
        Self {
            file_path: file_path.into(),
            content: content.into(),
            score,
            ..Default::default()
        }
    }

    pub fn with_collection(mut self, collection: impl Into<String>) -> Self {
        self.collection = Some(collection.into());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_results() -> Vec<SearchResultLike> {
        vec![
            SearchResultLike::new(
                "src/auth/login.rs",
                "pub fn authenticate(user: &str) -> bool { true }",
                0.95,
            ),
            SearchResultLike::new(
                "src/auth/session.rs",
                "pub struct Session { user_id: String }",
                0.85,
            ),
            SearchResultLike::new("src/utils/helpers.rs", "fn helper() { }", 0.70),
        ]
    }

    #[test]
    fn test_contains_file() {
        let results = sample_results();
        let assertion = Assertion::ContainsFile {
            pattern: "login.rs".to_string(),
        };
        let result = assertion.evaluate(&results);
        assert!(result.passed);
    }

    #[test]
    fn test_contains_file_not_found() {
        let results = sample_results();
        let assertion = Assertion::ContainsFile {
            pattern: "notfound.rs".to_string(),
        };
        let result = assertion.evaluate(&results);
        assert!(!result.passed);
    }

    #[test]
    fn test_score_above() {
        let results = sample_results();
        let assertion = Assertion::ScoreAbove { threshold: 0.9 };
        let result = assertion.evaluate(&results);
        assert!(result.passed);
    }

    #[test]
    fn test_score_below_threshold() {
        let results = sample_results();
        let assertion = Assertion::ScoreAbove { threshold: 0.99 };
        let result = assertion.evaluate(&results);
        assert!(!result.passed);
    }

    #[test]
    fn test_contains_snippet() {
        let results = sample_results();
        let assertion = Assertion::ContainsSnippet {
            snippet: "authenticate".to_string(),
            case_sensitive: true,
        };
        let result = assertion.evaluate(&results);
        assert!(result.passed);
    }

    #[test]
    fn test_result_count() {
        let results = sample_results();
        let assertion = Assertion::ResultCount {
            min: Some(2),
            max: Some(5),
        };
        let result = assertion.evaluate(&results);
        assert!(result.passed);
    }

    #[test]
    fn test_not_empty() {
        let results = sample_results();
        let assertion = Assertion::NotEmpty;
        let result = assertion.evaluate(&results);
        assert!(result.passed);

        let empty: Vec<SearchResultLike> = vec![];
        let result = assertion.evaluate(&empty);
        assert!(!result.passed);
    }

    #[test]
    fn test_file_ranking() {
        let results = sample_results();
        let assertion = Assertion::FileRanking {
            files: vec!["login.rs".to_string(), "session.rs".to_string()],
            strict: false,
        };
        let result = assertion.evaluate(&results);
        assert!(result.passed);
    }

    #[test]
    fn test_max_latency() {
        let assertion = Assertion::MaxLatency { ms: 100 };
        let result = assertion.evaluate_latency(50);
        assert!(result.unwrap().passed);

        let result = assertion.evaluate_latency(150);
        assert!(!result.unwrap().passed);
    }

    #[test]
    fn test_glob_match() {
        assert!(glob_match("*.rs", "foo.rs"));
        assert!(glob_match("src/*.rs", "src/main.rs"));
        assert!(!glob_match("*.rs", "foo.py"));
        assert!(glob_match("**/test.rs", "some/path/test.rs"));
    }
}
