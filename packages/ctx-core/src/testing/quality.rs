//! Quality testing framework
//!
//! This module provides a YAML-based quality testing framework for validating
//! search results, MCP tool outputs, and other system behaviors.
//!
//! # Test Format
//!
//! ```yaml
//! name: "Search Quality Tests"
//! tests:
//!   - name: "Find function definition"
//!     query: "authenticate function implementation"
//!     collection: "my_project"
//!     assertions:
//!       - type: contains_file
//!         pattern: "auth/login.rs"
//!       - type: score_above
//!         threshold: 0.8
//!       - type: max_latency
//!         ms: 500
//! ```

use crate::testing::assertions::{Assertion, AssertionResult, SearchResultLike};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Instant;

/// A suite of quality tests
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestSuite {
    /// Name of the test suite
    pub name: String,

    /// Description of what this suite tests
    #[serde(default)]
    pub description: String,

    /// Individual tests in this suite
    pub tests: Vec<QualityTest>,

    /// Setup commands to run before tests
    #[serde(default)]
    pub setup: Vec<SetupCommand>,

    /// Teardown commands to run after tests
    #[serde(default)]
    pub teardown: Vec<String>,

    /// Default settings for all tests
    #[serde(default)]
    pub defaults: TestDefaults,
}

/// A single quality test
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualityTest {
    /// Unique name for this test
    pub name: String,

    /// Description of what this test validates
    #[serde(default)]
    pub description: String,

    /// The query to execute
    pub query: String,

    /// Collection to search in (optional, uses default if not set)
    #[serde(default)]
    pub collection: Option<String>,

    /// Maximum number of results to request
    #[serde(default)]
    pub limit: Option<usize>,

    /// Assertions to validate
    pub assertions: Vec<Assertion>,

    /// Whether this test is skipped
    #[serde(default)]
    pub skip: bool,

    /// Tags for filtering tests
    #[serde(default)]
    pub tags: Vec<String>,

    /// Additional context or setup for this test
    #[serde(default)]
    pub context: Option<String>,
}

/// Setup command for test suite
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SetupCommand {
    /// Index a directory
    Index {
        path: String,
        collection: String,
    },
    /// Run a shell command
    Shell {
        command: String,
    },
    /// Wait for a condition
    Wait {
        seconds: u64,
    },
}

/// Default settings for tests in a suite
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TestDefaults {
    /// Default collection name
    #[serde(default)]
    pub collection: Option<String>,

    /// Default result limit
    #[serde(default)]
    pub limit: Option<usize>,

    /// Default timeout in ms
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

/// Result of running a single quality test
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualityTestResult {
    /// Name of the test
    pub test_name: String,

    /// Whether all assertions passed
    pub passed: bool,

    /// Individual assertion results
    pub assertions: Vec<AssertionResult>,

    /// Time taken to execute the test
    pub duration_ms: u64,

    /// Number of results returned
    pub result_count: usize,

    /// Error message if the test failed to run
    pub error: Option<String>,

    /// Whether the test was skipped
    pub skipped: bool,
}

impl QualityTestResult {
    /// Create a skipped test result
    pub fn skipped(test_name: String) -> Self {
        Self {
            test_name,
            passed: true,
            assertions: Vec::new(),
            duration_ms: 0,
            result_count: 0,
            error: None,
            skipped: true,
        }
    }

    /// Create an error test result
    pub fn error(test_name: String, error: impl Into<String>) -> Self {
        Self {
            test_name,
            passed: false,
            assertions: Vec::new(),
            duration_ms: 0,
            result_count: 0,
            error: Some(error.into()),
            skipped: false,
        }
    }
}

/// Summary of running a test suite
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestSuiteResult {
    /// Name of the suite
    pub suite_name: String,

    /// Total tests run
    pub total: usize,

    /// Tests passed
    pub passed: usize,

    /// Tests failed
    pub failed: usize,

    /// Tests skipped
    pub skipped: usize,

    /// Individual test results
    pub results: Vec<QualityTestResult>,

    /// Total duration in ms
    pub duration_ms: u64,
}

impl TestSuiteResult {
    /// Check if all tests passed
    pub fn all_passed(&self) -> bool {
        self.failed == 0
    }

    /// Get pass rate as percentage
    pub fn pass_rate(&self) -> f64 {
        if self.total == 0 {
            return 100.0;
        }
        (self.passed as f64 / (self.total - self.skipped) as f64) * 100.0
    }
}

impl TestSuite {
    /// Load a test suite from a YAML file
    pub fn from_yaml(path: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(path)?;
        let suite: Self = serde_yaml::from_str(&content)?;
        Ok(suite)
    }

    /// Load all test suites from a directory
    pub fn from_directory(dir: &Path) -> Result<Vec<Self>> {
        let mut suites = Vec::new();

        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();

            if path.extension().map(|e| e == "yaml" || e == "yml").unwrap_or(false) {
                match Self::from_yaml(&path) {
                    Ok(suite) => suites.push(suite),
                    Err(e) => {
                        tracing::warn!("Failed to load test suite from {:?}: {}", path, e);
                    }
                }
            }
        }

        Ok(suites)
    }
}

/// Runner for quality tests
pub struct QualityTestRunner<F>
where
    F: Fn(&str, Option<&str>, Option<usize>) -> Result<Vec<SearchResultLike>>,
{
    /// Function to execute search queries
    search_fn: F,

    /// Default collection
    default_collection: Option<String>,

    /// Default limit
    default_limit: usize,
}

impl<F> QualityTestRunner<F>
where
    F: Fn(&str, Option<&str>, Option<usize>) -> Result<Vec<SearchResultLike>>,
{
    /// Create a new test runner
    pub fn new(search_fn: F) -> Self {
        Self {
            search_fn,
            default_collection: None,
            default_limit: 10,
        }
    }

    /// Set the default collection
    pub fn with_default_collection(mut self, collection: impl Into<String>) -> Self {
        self.default_collection = Some(collection.into());
        self
    }

    /// Set the default limit
    pub fn with_default_limit(mut self, limit: usize) -> Self {
        self.default_limit = limit;
        self
    }

    /// Run a single test
    pub fn run_test(&self, test: &QualityTest) -> QualityTestResult {
        if test.skip {
            return QualityTestResult::skipped(test.name.clone());
        }

        let start = Instant::now();

        // Execute the search
        let collection = test
            .collection
            .as_deref()
            .or(self.default_collection.as_deref());
        let limit = test.limit.or(Some(self.default_limit));

        let results = match (self.search_fn)(&test.query, collection, limit) {
            Ok(r) => r,
            Err(e) => {
                return QualityTestResult::error(test.name.clone(), e.to_string());
            }
        };

        let duration_ms = start.elapsed().as_millis() as u64;

        // Evaluate assertions
        let mut assertion_results = Vec::new();
        let mut all_passed = true;

        for assertion in &test.assertions {
            // Check latency assertions separately
            if let Some(latency_result) = assertion.evaluate_latency(duration_ms) {
                if !latency_result.passed {
                    all_passed = false;
                }
                assertion_results.push(latency_result);
                continue;
            }

            let result = assertion.evaluate(&results);
            if !result.passed {
                all_passed = false;
            }
            assertion_results.push(result);
        }

        QualityTestResult {
            test_name: test.name.clone(),
            passed: all_passed,
            assertions: assertion_results,
            duration_ms,
            result_count: results.len(),
            error: None,
            skipped: false,
        }
    }

    /// Run all tests in a suite
    pub fn run_suite(&self, suite: &TestSuite) -> TestSuiteResult {
        let start = Instant::now();
        let mut results = Vec::new();
        let mut passed = 0;
        let mut failed = 0;
        let mut skipped = 0;

        for test in &suite.tests {
            let result = self.run_test(test);

            if result.skipped {
                skipped += 1;
            } else if result.passed {
                passed += 1;
            } else {
                failed += 1;
            }

            results.push(result);
        }

        TestSuiteResult {
            suite_name: suite.name.clone(),
            total: suite.tests.len(),
            passed,
            failed,
            skipped,
            results,
            duration_ms: start.elapsed().as_millis() as u64,
        }
    }

    /// Run tests matching a tag filter
    pub fn run_filtered(&self, suite: &TestSuite, tags: &[String]) -> TestSuiteResult {
        let filtered_tests: Vec<_> = suite
            .tests
            .iter()
            .filter(|t| {
                if tags.is_empty() {
                    return true;
                }
                tags.iter().any(|tag| t.tags.contains(tag))
            })
            .cloned()
            .collect();

        let filtered_suite = TestSuite {
            name: suite.name.clone(),
            description: suite.description.clone(),
            tests: filtered_tests,
            setup: suite.setup.clone(),
            teardown: suite.teardown.clone(),
            defaults: suite.defaults.clone(),
        };

        self.run_suite(&filtered_suite)
    }
}

/// Generate a report from test results
pub fn generate_report(result: &TestSuiteResult, format: ReportFormat) -> String {
    match format {
        ReportFormat::Text => generate_text_report(result),
        ReportFormat::Json => serde_json::to_string_pretty(result).unwrap_or_default(),
        ReportFormat::Markdown => generate_markdown_report(result),
    }
}

/// Report format options
#[derive(Debug, Clone, Copy)]
pub enum ReportFormat {
    Text,
    Json,
    Markdown,
}

fn generate_text_report(result: &TestSuiteResult) -> String {
    let mut output = String::new();

    output.push_str(&format!("Test Suite: {}\n", result.suite_name));
    output.push_str(&format!(
        "Results: {} passed, {} failed, {} skipped ({:.1}% pass rate)\n",
        result.passed,
        result.failed,
        result.skipped,
        result.pass_rate()
    ));
    output.push_str(&format!("Duration: {}ms\n\n", result.duration_ms));

    for test_result in &result.results {
        let status = if test_result.skipped {
            "SKIP"
        } else if test_result.passed {
            "PASS"
        } else {
            "FAIL"
        };

        output.push_str(&format!(
            "[{}] {} ({}ms, {} results)\n",
            status, test_result.test_name, test_result.duration_ms, test_result.result_count
        ));

        if let Some(ref error) = test_result.error {
            output.push_str(&format!("  Error: {}\n", error));
        }

        for assertion in &test_result.assertions {
            if !assertion.passed {
                output.push_str(&format!("  ✗ {}\n", assertion.message));
            }
        }
    }

    output
}

fn generate_markdown_report(result: &TestSuiteResult) -> String {
    let mut output = String::new();

    output.push_str(&format!("# Test Suite: {}\n\n", result.suite_name));

    let status_emoji = if result.all_passed() { "✅" } else { "❌" };
    output.push_str(&format!(
        "{} **{} passed**, **{} failed**, **{} skipped** ({:.1}% pass rate)\n\n",
        status_emoji,
        result.passed,
        result.failed,
        result.skipped,
        result.pass_rate()
    ));

    output.push_str(&format!("Total duration: {}ms\n\n", result.duration_ms));

    output.push_str("## Results\n\n");
    output.push_str("| Test | Status | Duration | Results |\n");
    output.push_str("|------|--------|----------|--------|\n");

    for test_result in &result.results {
        let status = if test_result.skipped {
            "⏭️ Skip"
        } else if test_result.passed {
            "✅ Pass"
        } else {
            "❌ Fail"
        };

        output.push_str(&format!(
            "| {} | {} | {}ms | {} |\n",
            test_result.test_name, status, test_result.duration_ms, test_result.result_count
        ));
    }

    // Add failure details
    let failures: Vec<_> = result.results.iter().filter(|r| !r.passed && !r.skipped).collect();
    if !failures.is_empty() {
        output.push_str("\n## Failures\n\n");
        for test_result in failures {
            output.push_str(&format!("### {}\n\n", test_result.test_name));

            if let Some(ref error) = test_result.error {
                output.push_str(&format!("**Error:** {}\n\n", error));
            }

            for assertion in &test_result.assertions {
                if !assertion.passed {
                    output.push_str(&format!("- ❌ {}\n", assertion.message));
                }
            }
            output.push_str("\n");
        }
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_search(
        query: &str,
        _collection: Option<&str>,
        limit: Option<usize>,
    ) -> Result<Vec<SearchResultLike>> {
        // Mock search that returns relevant results for "auth" queries
        if query.contains("auth") {
            Ok(vec![
                SearchResultLike::new("src/auth/login.rs", "fn authenticate() {}", 0.95),
                SearchResultLike::new("src/auth/session.rs", "struct Session {}", 0.85),
            ])
        } else {
            Ok(vec![SearchResultLike::new(
                "src/main.rs",
                "fn main() {}",
                0.5,
            )])
        }
    }

    #[test]
    fn test_run_single_test() {
        let runner = QualityTestRunner::new(mock_search);

        let test = QualityTest {
            name: "test_auth".to_string(),
            description: "Test auth search".to_string(),
            query: "authenticate function".to_string(),
            collection: None,
            limit: None,
            assertions: vec![
                Assertion::ContainsFile {
                    pattern: "login.rs".to_string(),
                },
                Assertion::ScoreAbove { threshold: 0.9 },
            ],
            skip: false,
            tags: vec![],
            context: None,
        };

        let result = runner.run_test(&test);
        assert!(result.passed);
        assert_eq!(result.assertions.len(), 2);
    }

    #[test]
    fn test_skipped_test() {
        let runner = QualityTestRunner::new(mock_search);

        let test = QualityTest {
            name: "skipped_test".to_string(),
            description: "".to_string(),
            query: "test".to_string(),
            collection: None,
            limit: None,
            assertions: vec![],
            skip: true,
            tags: vec![],
            context: None,
        };

        let result = runner.run_test(&test);
        assert!(result.skipped);
        assert!(result.passed);
    }

    #[test]
    fn test_suite_result() {
        let result = TestSuiteResult {
            suite_name: "test".to_string(),
            total: 10,
            passed: 8,
            failed: 1,
            skipped: 1,
            results: vec![],
            duration_ms: 100,
        };

        assert!(!result.all_passed());
        assert!((result.pass_rate() - 88.89).abs() < 0.1);
    }

    #[test]
    fn test_generate_text_report() {
        let result = TestSuiteResult {
            suite_name: "Sample Suite".to_string(),
            total: 2,
            passed: 1,
            failed: 1,
            skipped: 0,
            results: vec![
                QualityTestResult {
                    test_name: "passing_test".to_string(),
                    passed: true,
                    assertions: vec![],
                    duration_ms: 50,
                    result_count: 5,
                    error: None,
                    skipped: false,
                },
                QualityTestResult {
                    test_name: "failing_test".to_string(),
                    passed: false,
                    assertions: vec![AssertionResult::fail(
                        Assertion::NotEmpty,
                        "Results are empty",
                    )],
                    duration_ms: 30,
                    result_count: 0,
                    error: None,
                    skipped: false,
                },
            ],
            duration_ms: 80,
        };

        let report = generate_report(&result, ReportFormat::Text);
        assert!(report.contains("Sample Suite"));
        assert!(report.contains("PASS"));
        assert!(report.contains("FAIL"));
    }
}
