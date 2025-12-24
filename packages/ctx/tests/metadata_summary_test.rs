//! Integration tests for metadata_summary feature
//!
//! These tests verify that LLM-generated summaries are correctly:
//! 1. Generated during indexing when enabled
//! 2. Stored in Qdrant payload as "Summary"
//! 3. Extracted and displayed in search results
//!
//! Requires:
//! - Qdrant running on localhost:6334
//! - OpenAI API key or compatible endpoint configured in [chat] section
//!
//! Run with: `cargo test -p ctx --test metadata_summary_test -- --ignored`

use std::fs;
use tempfile::TempDir;

/// Helper to create a test directory with sample files
fn create_test_project() -> TempDir {
    let temp_dir = TempDir::new().expect("Failed to create temp dir");

    // Create a simple Rust file
    let rust_file = temp_dir.path().join("main.rs");
    fs::write(
        &rust_file,
        r#"
fn main() {
    println!("Hello, world!");
}

fn add(a: i32, b: i32) -> i32 {
    a + b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_add() {
        assert_eq!(add(2, 3), 5);
    }
}
"#,
    )
    .expect("Failed to write rust file");

    // Create a Python file
    let py_file = temp_dir.path().join("script.py");
    fs::write(
        &py_file,
        r#"
def hello():
    """Say hello to the world."""
    print("Hello from Python!")

def calculate_sum(numbers):
    """Calculate the sum of a list of numbers."""
    return sum(numbers)

if __name__ == "__main__":
    hello()
"#,
    )
    .expect("Failed to write python file");

    temp_dir
}

/// Integration test for indexing with metadata_summary enabled
/// Requires Qdrant and an LLM endpoint (OpenAI or compatible)
#[test]
#[ignore]
fn test_indexing_with_metadata_summary() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_project();

        let mut config = ctx::config::Config::load(None).unwrap_or_default();
        // Enable metadata_summary
        config.indexing.advanced.metadata_summary = true;
        config.indexing.advanced.sparse_embeddings = false;

        // Verify chat config is present (required for metadata_summary)
        if config.chat.is_none() {
            println!("Skipping test: [chat] configuration required for metadata_summary");
            return;
        }

        // Use SwiftidePipeline (not IndexingPipeline which is the primitive pipeline)
        let pipeline = ctx::indexer::SwiftidePipeline::new(config);

        let summary = pipeline
            .index(temp_dir.path(), "summary_test", true, false)
            .await
            .expect("Indexing with metadata_summary failed");

        assert!(summary.files_processed > 0, "Should process some files");
        assert!(summary.chunks_created > 0, "Should create some chunks");
        println!(
            "Indexed {} files with metadata_summary, created {} chunks in {:.2}s",
            summary.files_processed, summary.chunks_created, summary.duration_secs
        );
    });
}

/// Integration test to verify summaries appear in search results
/// Requires Qdrant, an LLM endpoint, and a previously indexed collection with summaries
#[test]
#[ignore]
fn test_summary_in_search_results() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_project();

        let mut config = ctx::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.metadata_summary = true;
        config.indexing.advanced.sparse_embeddings = false;

        // Verify chat config is present
        if config.chat.is_none() {
            println!("Skipping test: [chat] configuration required for metadata_summary");
            return;
        }

        // First index with metadata_summary enabled using SwiftidePipeline
        let pipeline = ctx::indexer::SwiftidePipeline::new(config.clone());
        pipeline
            .index(temp_dir.path(), "summary_search_test", true, false)
            .await
            .expect("Indexing failed");

        // Then search and check for summaries
        let search_engine = ctx::search::SearchEngine::new(config)
            .await
            .expect("Failed to create search engine");

        let results = search_engine
            .search("summary_search_test", "hello world function", 5)
            .await
            .expect("Search failed");

        assert!(!results.is_empty(), "Should find some results");

        // Check if any results have summaries
        let results_with_summary: Vec<_> = results.iter().filter(|r| r.summary.is_some()).collect();

        println!(
            "Found {} results, {} with summaries",
            results.len(),
            results_with_summary.len()
        );

        for result in &results {
            println!(
                "  {} (lines {}-{}) score: {:.3}",
                result.file_path, result.start_line, result.end_line, result.score
            );
            if let Some(ref summary) = result.summary {
                println!("    Summary: {}", summary);
            }
        }

        // At least some results should have summaries when metadata_summary is enabled
        assert!(
            !results_with_summary.is_empty(),
            "Expected at least one result with a summary"
        );
    });
}

/// Test that indexing gracefully handles missing chat config when metadata_summary is enabled
#[test]
#[ignore]
fn test_metadata_summary_graceful_degradation() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_project();

        // Load real config (for embedding settings) but remove chat config
        let mut config = ctx::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.metadata_summary = true;
        config.indexing.advanced.sparse_embeddings = false;
        config.chat = None; // Explicitly no chat config

        // Use SwiftidePipeline to test graceful degradation
        let pipeline = ctx::indexer::SwiftidePipeline::new(config);

        // Should still succeed - just skip summary generation
        let summary = pipeline
            .index(temp_dir.path(), "graceful_test", true, false)
            .await
            .expect("Indexing should succeed even without chat config");

        assert!(summary.files_processed > 0, "Should process some files");
        assert!(summary.chunks_created > 0, "Should create some chunks");
        println!(
            "Indexed {} files (graceful degradation), created {} chunks",
            summary.files_processed, summary.chunks_created
        );
    });
}
