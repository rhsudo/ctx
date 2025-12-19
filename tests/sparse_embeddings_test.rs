//! Integration tests for sparse embeddings functionality
//!
//! These tests verify that sparse embeddings can be enabled during indexing
//! and that search still works correctly.

use std::fs;
use tempfile::TempDir;

fn create_test_project() -> TempDir {
    let temp_dir = TempDir::new().expect("Failed to create temp dir");
    let src_path = temp_dir.path().join("src");
    fs::create_dir_all(&src_path).unwrap();

    fs::write(
        src_path.join("lib.rs"),
        r#"//! Test library for sparse embeddings
//!
//! This library tests sparse embedding functionality.

pub mod utils;

/// Main function that does something
pub fn main_function() {
    println!("Hello from main");
}

/// Helper function for testing
pub fn helper_function(x: i32) -> i32 {
    x * 2
}
"#,
    )
    .unwrap();

    fs::write(
        src_path.join("utils.rs"),
        r#"//! Utility functions
//!
//! Various utility functions for the library.

/// Calculate sum
pub fn calculate_sum(a: i32, b: i32) -> i32 {
    a + b
}

/// Calculate product
pub fn calculate_product(a: i32, b: i32) -> i32 {
    a * b
}
"#,
    )
    .unwrap();

    temp_dir
}

/// Test that indexing works with sparse embeddings enabled
#[test]
#[ignore]
fn test_indexing_with_sparse_embeddings() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_project();

        // Load config and explicitly enable sparse embeddings
        let mut config = ctx::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.sparse_embeddings = true;

        let pipeline = ctx::indexer::IndexingPipeline::new(config);

        let summary = pipeline
            .index(temp_dir.path(), "test_sparse_index", true)
            .await
            .expect("Indexing with sparse embeddings should succeed");

        assert!(summary.files_processed > 0, "Should process some files");
        assert!(summary.chunks_created > 0, "Should create some chunks");

        println!(
            "✅ Indexed {} files with sparse embeddings, created {} chunks in {:.2}s",
            summary.files_processed, summary.chunks_created, summary.duration_secs
        );
    });
}

/// Test that search works after indexing with sparse embeddings
///
/// This is the critical test that exposes the bug:
/// - Index with sparse_embeddings = true
/// - Then try to search
/// - Expected: Search should work
/// - Actual (bug): "Not existing vector name" error
#[test]
#[ignore]
fn test_search_with_sparse_embeddings() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_project();

        // Load config and explicitly enable sparse embeddings
        let mut config = ctx::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.sparse_embeddings = true;

        // Step 1: Index with sparse embeddings
        let pipeline = ctx::indexer::IndexingPipeline::new(config.clone());
        pipeline
            .index(temp_dir.path(), "test_sparse_search", true)
            .await
            .expect("Indexing failed");

        println!("✅ Indexing completed with sparse embeddings enabled");

        // Step 2: Try to search (this will fail with the bug)
        let search_engine = ctx::search::SearchEngine::new(config)
            .await
            .expect("Failed to create search engine");

        // This should work but currently fails with "Not existing vector name" error
        let results = search_engine
            .search("test_sparse_search", "helper function", 5)
            .await
            .expect("Search should work with sparse embeddings enabled");

        println!("✅ Search completed successfully");
        println!("Found {} results", results.len());

        // Verify we got some results
        assert!(
            !results.is_empty(),
            "Should find results for 'helper function'"
        );

        for result in &results {
            println!("  - {} (score: {:.3})", result.file_path, result.score);
        }
    });
}

/// Test that hybrid search works with sparse embeddings
#[test]
#[ignore]
fn test_hybrid_search_with_sparse_embeddings() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_project();

        // Load config and enable both sparse embeddings and hybrid search
        let mut config = ctx::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.sparse_embeddings = true;
        config.query.hybrid_search = true;

        // Index
        let pipeline = ctx::indexer::IndexingPipeline::new(config.clone());
        pipeline
            .index(temp_dir.path(), "test_sparse_hybrid", true)
            .await
            .expect("Indexing failed");

        println!("✅ Indexing completed with sparse embeddings + hybrid search");

        // Search with hybrid mode
        let search_engine = ctx::search::SearchEngine::new(config)
            .await
            .expect("Failed to create search engine");

        let results = search_engine
            .search("test_sparse_hybrid", "calculate sum product", 5)
            .await
            .expect("Hybrid search should work with sparse embeddings");

        println!("✅ Hybrid search completed successfully");
        println!("Found {} results", results.len());

        for result in &results {
            println!("  - {} (score: {:.3})", result.file_path, result.score);
        }
    });
}

/// Test the ACTUAL bug: collection created WITH sparse, config now has sparse, but search fails
///
/// This reproduces the real-world issue where:
/// 1. User indexed with sparse_embeddings = true (collection has sparse vectors)
/// 2. User's config still has sparse_embeddings = true
/// 3. Search fails with "Not existing vector name"
#[test]
#[ignore]
fn test_sparse_embeddings_actual_bug() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_project();
        let index_name = "test_sparse_bug";

        // Create config with sparse embeddings enabled (like user's config)
        let mut config = ctx::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.sparse_embeddings = true;

        println!("Config: sparse_embeddings = {}", config.indexing.advanced.sparse_embeddings);

        // Step 1: Index WITH sparse embeddings enabled
        let pipeline = ctx::indexer::IndexingPipeline::new(config.clone());
        pipeline
            .index(temp_dir.path(), index_name, true)
            .await
            .expect("Indexing with sparse embeddings failed");

        println!("✅ Indexed with sparse_embeddings = true");

        // Step 2: Search with the SAME config (sparse_embeddings still true)
        // This is what the user is doing - config hasn't changed
        let search_engine = ctx::search::SearchEngine::new(config.clone())
            .await
            .expect("Failed to create search engine");

        println!("Attempting search with sparse_embeddings = true...");

        // This SHOULD work but might fail with "Not existing vector name"
        match search_engine.search(index_name, "helper function", 5).await {
            Ok(results) => {
                println!("✅ Search succeeded! Found {} results", results.len());
                for r in &results {
                    println!("  - {}", r.file_path);
                }
            }
            Err(e) => {
                println!("❌ Search FAILED: {}", e);
                panic!("BUG REPRODUCED: Search failed even though config matches indexing config!\nError: {}", e);
            }
        }
    });
}

/// Test switching between sparse embeddings enabled/disabled
///
/// This tests the scenario where:
/// 1. Index with sparse_embeddings = false
/// 2. Re-index with sparse_embeddings = true (force=true)
/// 3. Search should work
#[test]
#[ignore]
fn test_sparse_embeddings_toggle() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_project();
        let index_name = "test_sparse_toggle";

        // Step 1: Index WITHOUT sparse embeddings
        let mut config = ctx::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.sparse_embeddings = false;

        let pipeline = ctx::indexer::IndexingPipeline::new(config.clone());
        pipeline
            .index(temp_dir.path(), index_name, true)
            .await
            .expect("First indexing failed");

        println!("✅ Step 1: Indexed without sparse embeddings");

        // Search should work
        let search_engine = ctx::search::SearchEngine::new(config.clone())
            .await
            .expect("Failed to create search engine");

        let results = search_engine
            .search(index_name, "helper", 5)
            .await
            .expect("Search without sparse should work");

        println!(
            "✅ Step 2: Search works without sparse embeddings ({} results)",
            results.len()
        );

        // Step 3: Re-index WITH sparse embeddings (force=true recreates collection)
        config.indexing.advanced.sparse_embeddings = true;

        let pipeline2 = ctx::indexer::IndexingPipeline::new(config.clone());
        pipeline2
            .index(temp_dir.path(), index_name, true)
            .await
            .expect("Re-indexing with sparse failed");

        println!("✅ Step 3: Re-indexed WITH sparse embeddings");

        // Step 4: Search should still work
        let search_engine2 = ctx::search::SearchEngine::new(config)
            .await
            .expect("Failed to create search engine");

        let results2 = search_engine2
            .search(index_name, "helper", 5)
            .await
            .expect("Search WITH sparse should work after re-indexing");

        println!(
            "✅ Step 4: Search works with sparse embeddings ({} results)",
            results2.len()
        );
    });
}
