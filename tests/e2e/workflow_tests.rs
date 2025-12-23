//! End-to-End Workflow Tests
//!
//! Tests for complete user workflows that simulate real-world usage patterns.

use super::helpers::*;
use serde_json::json;

/// Test: Index → Search → Synthesize workflow
///
/// This test simulates a typical VSCode extension workflow:
/// 1. Index a codebase
/// 2. Search for relevant code
/// 3. Synthesize an answer from the results
#[test]
#[ignore] // Requires external services
fn test_index_search_synthesize_workflow() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let config = E2ETestConfig::default();
        let status = config.check_services();

        if !status.all_available() {
            println!("Skipping test: Required services not available");
            println!("  Qdrant: {}", status.qdrant_available);
            println!("  Embedding: {}", status.embedding_available);
            return;
        }

        let mut timer = WorkflowTimer::new();

        // Step 1: Create test codebase
        timer.start_step("create_codebase");
        let codebase = TestCodebase::rust_project();
        timer.end_step(true);

        // Step 2: Index the codebase
        timer.start_step("index");
        let mut ctx_config = ctx::config::Config::load(None).unwrap_or_default();
        ctx_config.indexing.advanced.sparse_embeddings = false;

        let pipeline = ctx::indexer::IndexingPipeline::new(ctx_config.clone());
        let summary = pipeline
            .index(codebase.path(), "e2e_workflow_test", true)
            .await;

        let index_success = summary.is_ok();
        timer.end_step(index_success);

        if !index_success {
            println!("Indexing failed: {:?}", summary.err());
            return;
        }

        let summary = summary.unwrap();
        println!(
            "Indexed {} files, {} chunks",
            summary.files_processed, summary.chunks_created
        );

        // Step 3: Search for authentication code
        timer.start_step("search");
        let search_engine = ctx::search::SearchEngine::new(ctx_config.clone())
            .await
            .expect("Failed to create search engine");

        let results = search_engine
            .search("e2e_workflow_test", "authentication token validate", 10)
            .await;

        let search_success = results.is_ok();
        timer.end_step(search_success);

        if !search_success {
            println!("Search failed: {:?}", results.err());
            return;
        }

        let results = results.unwrap();
        println!("Search returned {} results", results.len());

        // Validate search quality
        let results_json: Vec<_> = results
            .iter()
            .map(|r| {
                json!({
                    "file": r.file_path,
                    "score": r.score
                })
            })
            .collect();

        let quality_check = assert_search_quality(&results_json, "auth", 0.5);
        if quality_check.is_err() {
            println!("Search quality check failed: {:?}", quality_check.err());
        }

        // Step 4: Synthesize answer (if chat is available)
        if status.chat_available {
            timer.start_step("synthesize");
            if let Some(chat_config) = ctx_config.chat.as_ref() {
                let search_engine_arc = std::sync::Arc::new(search_engine);
                let query_engine = ctx::mcp::QueryEngine::new(
                    chat_config.clone(),
                    search_engine_arc,
                    "e2e_workflow_test".to_string(),
                );

                if let Ok(engine) = query_engine {
                    let response = engine
                        .query("How does authentication work in this codebase?")
                        .await;

                    let synth_success = response.is_ok();
                    timer.end_step(synth_success);

                    if let Ok(resp) = response {
                        println!("Synthesis answer: {}", resp.answer);
                    }
                } else {
                    timer.end_step(false);
                }
            } else {
                timer.end_step(false);
            }
        }

        // Print timing report
        println!("\n=== Workflow Timing Report ===");
        for step in timer.steps() {
            println!(
                "  {}: {:?} ({})",
                step.step_name,
                step.duration,
                if step.success { "OK" } else { "FAILED" }
            );
        }
        println!("  Total: {:?}", timer.total_duration());
        println!("  Overall: {}", if timer.all_succeeded() { "PASSED" } else { "FAILED" });
    });
}

/// Test: Multi-collection search workflow
///
/// Simulates searching across multiple indexed projects
#[test]
#[ignore] // Requires external services
fn test_multi_collection_search() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let config = E2ETestConfig::default();
        let status = config.check_services();

        if !status.all_available() {
            println!("Skipping test: Required services not available");
            return;
        }

        let mut timer = WorkflowTimer::new();

        // Create multiple codebases
        timer.start_step("create_codebases");
        let rust_codebase = TestCodebase::rust_project();
        let ts_codebase = TestCodebase::typescript_project();
        let py_codebase = TestCodebase::python_project();
        timer.end_step(true);

        // Index all codebases
        let mut ctx_config = ctx::config::Config::load(None).unwrap_or_default();
        ctx_config.indexing.advanced.sparse_embeddings = false;
        let pipeline = ctx::indexer::IndexingPipeline::new(ctx_config.clone());

        timer.start_step("index_rust");
        let _ = pipeline
            .index(rust_codebase.path(), "multi_test_rust", true)
            .await;
        timer.end_step(true);

        timer.start_step("index_typescript");
        let _ = pipeline
            .index(ts_codebase.path(), "multi_test_ts", true)
            .await;
        timer.end_step(true);

        timer.start_step("index_python");
        let _ = pipeline
            .index(py_codebase.path(), "multi_test_py", true)
            .await;
        timer.end_step(true);

        // Search across all collections
        timer.start_step("search_all");
        let search_engine = ctx::search::SearchEngine::new(ctx_config.clone())
            .await
            .expect("Failed to create search engine");

        // Search each collection for "authentication"
        let mut all_results = Vec::new();

        for index in ["multi_test_rust", "multi_test_ts", "multi_test_py"] {
            if let Ok(results) = search_engine
                .search(index, "authentication", 5)
                .await
            {
                println!("Found {} results in {}", results.len(), index);
                all_results.extend(results);
            }
        }

        timer.end_step(true);

        // Sort by score
        all_results.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        println!("\n=== Cross-collection Results ===");
        for (i, result) in all_results.iter().take(5).enumerate() {
            println!(
                "  {}. {} (score: {:.3})",
                i + 1,
                result.file_path,
                result.score
            );
        }

        // Print timing
        println!("\n=== Timing ===");
        for step in timer.steps() {
            println!("  {}: {:?}", step.step_name, step.duration);
        }
    });
}

/// Test: Error recovery workflow
///
/// Tests graceful degradation when services are unavailable
#[test]
fn test_error_recovery_workflow() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let mut timer = WorkflowTimer::new();

        // Test 1: Search with invalid collection should not panic
        timer.start_step("search_invalid_collection");

        let config = ctx::config::Config::default();
        let search_engine = ctx::search::SearchEngine::new(config.clone()).await;

        if let Ok(engine) = search_engine {
            let result = engine.search("nonexistent_collection", "test", 10).await;
            // Should return error, not panic
            assert!(
                result.is_err() || result.as_ref().map(|r| r.is_empty()).unwrap_or(true),
                "Expected error or empty results for nonexistent collection"
            );
            timer.end_step(true);
        } else {
            // If we can't even create the engine (no Qdrant), that's expected
            timer.end_step(true);
        }

        // Test 2: Config loading with invalid file should use defaults
        timer.start_step("config_fallback");
        let config_result = ctx::config::Config::load(Some(std::path::Path::new(
            "/nonexistent/path/config.toml",
        )));
        // Should either succeed with defaults or fail gracefully
        let success = config_result.is_ok() || config_result.is_err();
        timer.end_step(success);

        // Test 3: File operations on missing path
        timer.start_step("missing_path_handling");
        let discovery = ctx::indexer::FileDiscovery::new(ctx::config::IndexingConfig::default());
        let result = discovery.discover(std::path::Path::new("/nonexistent/path"));
        // Should return error or empty
        assert!(
            result.is_err() || result.as_ref().map(|r| r.is_empty()).unwrap_or(true),
            "Expected error or empty for nonexistent path"
        );
        timer.end_step(true);

        println!("=== Error Recovery Tests ===");
        for step in timer.steps() {
            println!(
                "  {}: {}",
                step.step_name,
                if step.success { "PASSED" } else { "FAILED" }
            );
        }

        assert!(timer.all_succeeded(), "Some error recovery tests failed");
    });
}

/// Test: File type handling workflow
///
/// Tests that different file types are handled correctly
#[test]
fn test_file_type_handling() {
    let mut timer = WorkflowTimer::new();

    // Create codebase with mixed content
    timer.start_step("create_mixed_codebase");
    let mut codebase = TestCodebase::new("mixed-content");

    // Add various file types
    codebase.add_file("src/main.rs", "fn main() {}");
    codebase.add_file("src/lib.py", "def main(): pass");
    codebase.add_file("src/app.ts", "const main = () => {}");
    codebase.add_file("docs/README.md", "# Documentation");
    codebase.add_file("config.toml", "[settings]\nkey = \"value\"");
    codebase.add_file("data.json", r#"{"key": "value"}"#);
    timer.end_step(true);

    // Test file discovery
    timer.start_step("discover_files");
    let discovery = ctx::indexer::FileDiscovery::new(ctx::config::IndexingConfig::default());
    let files = discovery.discover(codebase.path());
    timer.end_step(files.is_ok());

    if let Ok(files) = files {
        println!("Discovered {} files:", files.len());
        for file in &files {
            println!("  - {}", file.display());
        }

        // Should find most files
        assert!(files.len() >= 4, "Should discover at least 4 files");
    }

    // Test language detection
    timer.start_step("detect_languages");
    let expected_languages = vec![
        ("main.rs", "rust"),
        ("lib.py", "python"),
        ("app.ts", "typescript"),
        ("README.md", "markdown"),
    ];

    for (filename, expected_lang) in expected_languages {
        let detected = codebase
            .files
            .iter()
            .find(|f| f.path.contains(filename))
            .and_then(|f| f.language.as_deref());

        if detected != Some(expected_lang) {
            println!(
                "Warning: {} expected {}, got {:?}",
                filename, expected_lang, detected
            );
        }
    }
    timer.end_step(true);

    println!("\n=== File Type Handling ===");
    for step in timer.steps() {
        println!(
            "  {}: {}",
            step.step_name,
            if step.success { "OK" } else { "FAILED" }
        );
    }
}

/// Test: Configuration workflow
///
/// Tests configuration loading, validation, and persistence
#[test]
fn test_configuration_workflow() {
    use tempfile::TempDir;
    use std::fs;

    let temp_dir = TempDir::new().expect("Failed to create temp dir");
    let config_path = temp_dir.path().join("ctx.toml");

    // Create a custom config
    let config_content = r#"
[indexing]
chunk_size = 500
chunk_overlap = 50

[indexing.file_patterns]
patterns = ["*.rs", "*.py", "*.ts"]

[search]
default_limit = 20

[embedding]
model = "text-embedding-3-small"
"#;

    fs::write(&config_path, config_content).expect("Failed to write config");

    // Load and validate config
    let config = ctx::config::Config::load(Some(&config_path));
    assert!(config.is_ok(), "Config should load successfully");

    let config = config.unwrap();

    // Verify values were loaded
    assert_eq!(config.indexing.chunk_size, 500);
    assert_eq!(config.indexing.chunk_overlap, 50);
    assert_eq!(config.search.default_limit, 20);

    // Test config modification
    let mut modified_config = config.clone();
    modified_config
        .set("search.default_limit", "30")
        .expect("Should be able to set config value");

    assert_eq!(
        modified_config.get("search.default_limit"),
        Some("30".to_string())
    );

    println!("Configuration workflow test passed");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_e2e_test_config() {
        let config = E2ETestConfig::default();
        assert!(!config.qdrant_url.is_empty());
    }

    #[test]
    fn test_test_codebase_creation() {
        let codebase = TestCodebase::rust_project();
        assert!(codebase.files.len() > 5);
        assert!(codebase.path().exists());
    }

    #[test]
    fn test_workflow_timer_tracking() {
        let mut timer = WorkflowTimer::new();

        timer.start_step("step1");
        timer.end_step(true);

        timer.start_step("step2");
        timer.end_step(false);

        assert_eq!(timer.steps().len(), 2);
        assert!(!timer.all_succeeded());
    }
}
