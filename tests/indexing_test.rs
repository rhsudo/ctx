//! Integration tests for the indexing pipeline
//!
//! These tests verify file discovery, chunking, and configuration handling.
//! Tests that require external services (Qdrant, OpenAI) are marked with `#[ignore]`
//! and can be run with: `cargo test -- --ignored`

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

    // Create a nested directory with a file
    let nested_dir = temp_dir.path().join("src");
    fs::create_dir(&nested_dir).expect("Failed to create nested dir");

    let nested_file = nested_dir.join("lib.rs");
    fs::write(
        &nested_file,
        r#"
//! A sample library

pub struct Config {
    pub name: String,
    pub value: i32,
}

impl Config {
    pub fn new(name: &str, value: i32) -> Self {
        Self {
            name: name.to_string(),
            value,
        }
    }
}
"#,
    )
    .expect("Failed to write nested file");

    // Create an ignored directory
    let ignored_dir = temp_dir.path().join("node_modules");
    fs::create_dir(&ignored_dir).expect("Failed to create ignored dir");

    let ignored_file = ignored_dir.join("index.js");
    fs::write(&ignored_file, "// This should be ignored").expect("Failed to write ignored file");

    temp_dir
}

#[test]
fn test_file_discovery_finds_code_files() {
    let temp_dir = create_test_project();

    // Use the indexer's file discovery
    let config = ctx::config::IndexingConfig::default();
    let discovery = ctx::indexer::FileDiscovery::new(config);

    let files = discovery
        .discover(temp_dir.path())
        .expect("Discovery failed");

    // Should find main.rs, script.py, and src/lib.rs
    assert!(
        files.len() >= 3,
        "Expected at least 3 files, found {}",
        files.len()
    );

    // Verify file extensions are correct
    let extensions: Vec<_> = files
        .iter()
        .filter_map(|p| p.extension().and_then(|e| e.to_str()))
        .collect();

    assert!(extensions.contains(&"rs"), "Should find .rs files");
    assert!(extensions.contains(&"py"), "Should find .py files");
}

#[test]
fn test_file_discovery_ignores_node_modules() {
    let temp_dir = create_test_project();

    let config = ctx::config::IndexingConfig::default();
    let discovery = ctx::indexer::FileDiscovery::new(config);

    let files = discovery
        .discover(temp_dir.path())
        .expect("Discovery failed");

    // Should not find any files in node_modules
    for file in &files {
        let path_str = file.to_string_lossy();
        assert!(
            !path_str.contains("node_modules"),
            "Should not include files from node_modules: {}",
            path_str
        );
    }
}

#[test]
fn test_file_discovery_with_custom_patterns() {
    let temp_dir = create_test_project();

    // Only look for Rust files
    let mut config = ctx::config::IndexingConfig::default();
    config.file_patterns = vec!["*.rs".to_string()];

    let discovery = ctx::indexer::FileDiscovery::new(config);
    let files = discovery
        .discover(temp_dir.path())
        .expect("Discovery failed");

    // Should only find .rs files
    for file in &files {
        let ext = file.extension().and_then(|e| e.to_str());
        assert_eq!(ext, Some("rs"), "Should only find .rs files: {:?}", file);
    }
}

#[test]
fn test_config_default_values() {
    let config = ctx::config::Config::default();

    assert_eq!(config.indexing.chunk_size, 4000);
    assert_eq!(config.indexing.chunk_overlap, 512);
    assert_eq!(config.embedding.model, "text-embedding-3-small");
    assert_eq!(config.embedding.vector_size, 4096);
    assert_eq!(config.qdrant.url, "http://localhost:6334");
    assert_eq!(config.mcp.transport, "stdio");
}

#[test]
fn test_config_from_toml() {
    let toml_content = r#"
[indexing]
chunk_size = 500
chunk_overlap = 100

[embedding]
model = "nomic-embed-text"
api_base = "http://localhost:11434/v1"
vector_size = 768

[qdrant]
url = "http://custom-qdrant:6334"
collection_prefix = "test"

[mcp]
transport = "sse"
sse_port = 9090
"#;

    let config: ctx::config::Config = toml::from_str(toml_content).expect("Failed to parse TOML");

    assert_eq!(config.indexing.chunk_size, 500);
    assert_eq!(config.indexing.chunk_overlap, 100);
    assert_eq!(config.embedding.model, "nomic-embed-text");
    assert_eq!(
        config.embedding.api_base,
        Some("http://localhost:11434/v1".to_string())
    );
    assert_eq!(config.embedding.vector_size, 768);
    assert_eq!(config.qdrant.url, "http://custom-qdrant:6334");
    assert_eq!(config.qdrant.collection_prefix, "test");
    assert_eq!(config.mcp.transport, "sse");
    assert_eq!(config.mcp.sse_port, 9090);
}

#[test]
fn test_config_load_from_file() {
    let temp_dir = TempDir::new().expect("Failed to create temp dir");
    let config_path = temp_dir.path().join("ctx.toml");

    fs::write(
        &config_path,
        r#"
[indexing]
chunk_size = 2000

[embedding]
model = "text-embedding-ada-002"
"#,
    )
    .expect("Failed to write config");

    let config = ctx::config::Config::load(Some(&config_path)).expect("Failed to load config");

    assert_eq!(config.indexing.chunk_size, 2000);
    assert_eq!(config.embedding.model, "text-embedding-ada-002");
    // Other values should be defaults
    assert_eq!(config.indexing.chunk_overlap, 512);
}

#[test]
fn test_chunk_metadata_serialization() {
    let metadata = ctx::indexer::ChunkMetadata {
        file_path: "/path/to/file.rs".to_string(),
        content: "fn main() {}".to_string(),
        start_line: 1,
        end_line: 10,
        language: Some("rust".to_string()),
        content_type: Some("code".to_string()),
        symbol_scope: None,
        scope_kind: None,
    };

    let json = serde_json::to_string(&metadata).expect("Failed to serialize");
    let deserialized: ctx::indexer::ChunkMetadata =
        serde_json::from_str(&json).expect("Failed to deserialize");

    assert_eq!(deserialized.file_path, metadata.file_path);
    assert_eq!(deserialized.content, metadata.content);
    assert_eq!(deserialized.start_line, metadata.start_line);
    assert_eq!(deserialized.end_line, metadata.end_line);
    assert_eq!(deserialized.language, metadata.language);
}

/// Integration test that requires Qdrant to be running
/// Run with: `cargo test -- --ignored`
#[test]
#[ignore]
fn test_full_indexing_pipeline() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_project();

        let mut config = ctx::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.sparse_embeddings = false;
        let pipeline = ctx::indexer::IndexingPipeline::new(config);

        let summary = pipeline
            .index(temp_dir.path(), "test_index", true)
            .await
            .expect("Indexing failed");

        assert!(summary.files_processed > 0, "Should process some files");
        assert!(summary.chunks_created > 0, "Should create some chunks");
        println!(
            "Indexed {} files, created {} chunks in {:.2}s",
            summary.files_processed, summary.chunks_created, summary.duration_secs
        );
    });
}

/// Integration test that requires both Qdrant and OpenAI/embedding endpoint
/// Run with: `cargo test -- --ignored`
#[test]
#[ignore]
fn test_search_after_indexing() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_project();
        let mut config = ctx::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.sparse_embeddings = false;

        // First index
        let pipeline = ctx::indexer::IndexingPipeline::new(config.clone());
        pipeline
            .index(temp_dir.path(), "search_test", true)
            .await
            .expect("Indexing failed");

        // Then search
        let search_engine = ctx::search::SearchEngine::new(config)
            .await
            .expect("Failed to create search engine");

        let results = search_engine
            .search("search_test", "hello world", 5)
            .await
            .expect("Search failed");

        assert!(!results.is_empty(), "Should find some results");
        println!("Found {} results", results.len());

        for result in &results {
            println!(
                "  {} (lines {}-{}) score: {:.3}",
                result.file_path, result.start_line, result.end_line, result.score
            );
        }
    });
}

/// Integration test for incremental indexing (single file re-index)
/// Run with: `cargo test -- --ignored`
#[test]
#[ignore]
fn test_incremental_indexing() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_project();
        let mut config = ctx::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.sparse_embeddings = false;
        let pipeline = ctx::indexer::IndexingPipeline::new(config.clone());

        // Initial full index
        let summary = pipeline
            .index(temp_dir.path(), "incremental_test", true)
            .await
            .expect("Initial indexing failed");

        println!(
            "Initial: {} files, {} chunks",
            summary.files_processed, summary.chunks_created
        );

        // Modify a single file
        let rust_file = temp_dir.path().join("main.rs");
        fs::write(
            &rust_file,
            r#"
fn main() {
    println!("Modified content!");
    do_something_new();
}

fn do_something_new() {
    println!("This is new code added during watch");
}
"#,
        )
        .expect("Failed to modify file");

        // Re-index single file
        let chunks = pipeline
            .index_single_file(&rust_file, "incremental_test")
            .await
            .expect("Incremental indexing failed");

        println!("Re-indexed main.rs: {} chunks", chunks);
        assert!(chunks > 0, "Should create at least one chunk");

        // Remove file from index
        let py_file = temp_dir.path().join("script.py");
        pipeline
            .remove_file_from_index(&py_file, "incremental_test")
            .await
            .expect("Failed to remove file from index");

        println!("Removed script.py from index");
    });
}

#[test]
fn test_watcher_pattern_filtering() {
    use ctx::indexer::FileWatcher;

    let config = ctx::config::IndexingConfig {
        file_patterns: vec!["*.rs".to_string(), "*.py".to_string()],
        ignore_patterns: vec!["target/".to_string(), "*.lock".to_string()],
        ..Default::default()
    };

    // Test include patterns via the public interface
    // Note: FileWatcher's filter methods are private, so we test via watch behavior
    // This test verifies the configuration is set up correctly

    let temp_dir = TempDir::new().expect("Failed to create temp dir");
    let _watcher = FileWatcher::new(config, temp_dir.path().to_path_buf(), 100);

    // Watcher should be constructable with these patterns
    // Actual filtering is tested in the watcher module's unit tests
}

/// Integration test for indexing with metadata_summary enabled
/// Requires Qdrant and an LLM endpoint (OpenAI or compatible)
/// Run with: `cargo test -- --ignored test_indexing_with_metadata_summary`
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

        let pipeline = ctx::indexer::IndexingPipeline::new(config);

        let summary = pipeline
            .index(temp_dir.path(), "summary_test", true)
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
/// Run with: `cargo test -- --ignored test_summary_in_search_results`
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

        // First index with metadata_summary enabled
        let pipeline = ctx::indexer::IndexingPipeline::new(config.clone());
        pipeline
            .index(temp_dir.path(), "summary_search_test", true)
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

        // Create config with metadata_summary enabled but NO chat config
        let mut config = ctx::config::Config::default();
        config.indexing.advanced.metadata_summary = true;
        config.indexing.advanced.sparse_embeddings = false;
        config.chat = None; // Explicitly no chat config

        let pipeline = ctx::indexer::IndexingPipeline::new(config);

        // Should still succeed - just skip summary generation
        let summary = pipeline
            .index(temp_dir.path(), "graceful_test", true)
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
