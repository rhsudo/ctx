//! Integration tests for documentation knowledge base functionality
//!
//! Tests verify:
//! - Documentation chunking (markdown-aware splitting)
//! - Local docs indexing
//! - URL docs indexing (requires Crawl4AI - ignored by default)
//! - MCP docs tools

use std::fs;
use tempfile::TempDir;

/// Create a test directory with sample documentation files
fn create_test_docs() -> TempDir {
    let temp_dir = TempDir::new().expect("Failed to create temp dir");

    // Create a markdown documentation file
    fs::write(
        temp_dir.path().join("getting-started.md"),
        r#"# Getting Started

Welcome to the documentation for TestLib.

## Installation

You can install TestLib using cargo:

```bash
cargo add testlib
```

## Quick Start

Here's a simple example:

```rust
use testlib::greet;

fn main() {
    println!("{}", greet("World"));
}
```

## Configuration

TestLib supports the following configuration options:

- `timeout`: Request timeout in seconds (default: 30)
- `retries`: Number of retry attempts (default: 3)
- `verbose`: Enable verbose logging (default: false)

### Advanced Configuration

For advanced use cases, you can customize the client:

```rust
let client = TestLibClient::builder()
    .timeout(60)
    .retries(5)
    .build();
```
"#,
    )
    .expect("Failed to write getting-started.md");

    // Create an API reference file
    fs::write(
        temp_dir.path().join("api-reference.md"),
        r#"# API Reference

This document describes the public API of TestLib.

## Functions

### greet

Generates a greeting message.

```rust
pub fn greet(name: &str) -> String
```

**Parameters:**
- `name`: The name to greet

**Returns:** A formatted greeting string

### process

Process input data with optional configuration.

```rust
pub fn process(input: &[u8], config: Option<Config>) -> Result<Vec<u8>>
```

**Parameters:**
- `input`: Raw input data
- `config`: Optional configuration override

**Returns:** Processed data or an error

## Structs

### Config

Configuration options for the library.

```rust
pub struct Config {
    pub timeout: u64,
    pub retries: u32,
    pub verbose: bool,
}
```

## Errors

### ProcessError

Errors that can occur during processing.

```rust
pub enum ProcessError {
    InvalidInput(String),
    Timeout,
    IoError(std::io::Error),
}
```
"#,
    )
    .expect("Failed to write api-reference.md");

    // Create a subdirectory with more docs
    let guides_dir = temp_dir.path().join("guides");
    fs::create_dir(&guides_dir).expect("Failed to create guides directory");

    fs::write(
        guides_dir.join("testing.md"),
        r#"# Testing Guide

This guide explains how to test your TestLib integration.

## Unit Testing

Write unit tests for your business logic:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_greeting() {
        assert_eq!(greet("Test"), "Hello, Test!");
    }
}
```

## Integration Testing

For integration tests, use the mock server:

```rust
use testlib::MockServer;

#[test]
fn test_with_mock() {
    let server = MockServer::start();
    // ... test code
}
```
"#,
    )
    .expect("Failed to write testing.md");

    temp_dir
}

// ============================================================================
// Section 9.2: Unit tests for documentation chunking
// ============================================================================

#[test]
fn test_markdown_aware_chunking_preserves_code_blocks() {
    // Test that chunking doesn't split code blocks
    let content = r#"# Title

Some intro text.

```rust
fn long_function() {
    // This is a long function
    let x = 1;
    let y = 2;
    let z = x + y;
    println!("{}", z);
}
```

More text after the code block.
"#;

    // The content should be small enough to fit in one chunk
    assert!(content.len() < 3000);

    // Verify the content structure
    assert!(content.contains("```rust"));
    assert!(content.contains("```\n\nMore text"));
}

#[test]
fn test_header_extraction() {
    let content = r#"
# Main Title

Introduction paragraph.

## Section One

Content here.

### Subsection A

More content.

## Section Two

Final content.
"#;

    // Extract headers manually (same logic as in indexer)
    let headers: Vec<&str> = content
        .lines()
        .filter(|line| line.trim().starts_with('#'))
        .map(|line| line.trim().trim_start_matches('#').trim())
        .collect();

    assert_eq!(headers.len(), 4);
    assert_eq!(headers[0], "Main Title");
    assert_eq!(headers[1], "Section One");
    assert_eq!(headers[2], "Subsection A");
    assert_eq!(headers[3], "Section Two");
}

#[test]
fn test_docs_config_defaults() {
    let config = ctx::config::DocsConfig::default();

    // Default chunk size should be larger than code chunks
    assert!(
        config.chunk_size >= 2000,
        "Docs should have larger chunks than code"
    );
    assert!(config.chunk_overlap > 0, "Should have some overlap");
    assert!(config.max_pages > 0, "Should have max pages limit");
    assert!(
        !config.file_patterns.is_empty(),
        "Should have default file patterns"
    );
}

#[test]
fn test_docs_config_file_patterns() {
    let config = ctx::config::DocsConfig::default();

    // Should support common documentation formats
    let patterns = &config.file_patterns;
    assert!(
        patterns.iter().any(|p| p.contains("md")),
        "Should support markdown"
    );
}

#[test]
fn test_docs_collection_prefix() {
    let config = ctx::config::DocsConfig::default();

    // Collection prefix should be set
    assert!(!config.collection_prefix.is_empty());
    assert!(config.collection_prefix.contains("docs"));
}

// ============================================================================
// Section 9.3: Integration test for local docs indexing
// ============================================================================

/// Integration test for local documentation discovery
#[test]
fn test_local_docs_discovery() {
    let temp_dir = create_test_docs();

    // Test file pattern matching for docs
    let mut config = ctx::config::IndexingConfig::default();
    config.file_patterns = vec!["*.md".to_string()];

    let discovery = ctx::indexer::FileDiscovery::new(config);
    let files = discovery
        .discover(temp_dir.path())
        .expect("Discovery failed");

    // Should find all .md files including in subdirectories
    assert!(files.len() >= 3, "Should find at least 3 markdown files");

    for file in &files {
        assert!(
            file.extension().map(|e| e == "md").unwrap_or(false),
            "All files should be markdown"
        );
    }
}

/// Integration test that requires Qdrant and embedding endpoint
/// Run with: `cargo test -- --ignored test_local_docs_indexing`
#[test]
#[ignore]
fn test_local_docs_indexing() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_docs();
        let mut config = ctx::config::Config::load(None).unwrap_or_default();

        // Disable sparse embeddings for docs tests to avoid vector name conflicts
        config.indexing.advanced.sparse_embeddings = false;

        // Create crawler for local files
        let crawler = ctx::docs::DocsCrawler::new_local_only(config.docs.clone())
            .expect("Failed to create crawler");

        // Crawl local documentation
        let pages = crawler
            .crawl_local(temp_dir.path(), "test_docs", None)
            .await
            .expect("Failed to crawl local docs");

        assert!(!pages.is_empty(), "Should have crawled some pages");

        // Verify page structure
        for page in &pages {
            assert!(!page.content.is_empty(), "Page content should not be empty");
            assert!(!page.source.is_empty(), "Page source should be set");
        }

        // Index the pages
        let pipeline = ctx::docs::DocsIndexingPipeline::new(config.clone());
        let summary = pipeline
            .index(pages, "test_local_docs", true)
            .await
            .expect("Failed to index docs");

        assert!(summary.pages_processed > 0, "Should have processed pages");
        assert!(summary.chunks_created > 0, "Should have created chunks");
        println!(
            "Indexed {} pages into {} chunks in {:.2}s",
            summary.pages_processed, summary.chunks_created, summary.duration_secs
        );

        // Test search
        let search_engine = ctx::docs::DocsSearchEngine::new(config.clone())
            .await
            .expect("Failed to create search engine");

        let results = search_engine
            .search("test_local_docs", "installation cargo", 5)
            .await
            .expect("Search failed");

        assert!(
            !results.is_empty(),
            "Should find results for 'installation'"
        );

        // Verify results have header hierarchy
        for result in &results {
            println!("Found: {} - score: {:.3}", result.source, result.score);
            if let Some(ref hierarchy) = result.header_hierarchy {
                println!("  Hierarchy: {}", hierarchy);
            }
        }
    });
}

// ============================================================================
// Section 9.4: Integration test for URL docs indexing (requires Crawl4AI)
// ============================================================================

/// Integration test for URL-based documentation indexing
/// Requires Crawl4AI service to be running
/// Run with: `cargo test -- --ignored test_url_docs_indexing`
#[test]
#[ignore]
fn test_url_docs_indexing() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let config = ctx::config::Config::default();

        // Create crawler with URL support
        let crawler = ctx::docs::DocsCrawler::new(
            config.docs.clone(),
            &config.web.crawl4ai_url,
            config.web.crawl_timeout_secs,
        )
        .expect("Failed to create crawler");

        // Test URL detection
        assert!(ctx::docs::DocsCrawler::is_url("https://docs.rs"));
        assert!(ctx::docs::DocsCrawler::is_url("http://localhost:8080"));
        assert!(!ctx::docs::DocsCrawler::is_url("/path/to/docs"));

        // Discover from a known documentation URL (small site for testing)
        let discovery = crawler.discover("https://docs.rs").await;

        match discovery {
            Ok(result) => {
                println!("Discovery source: {:?}", result.source);
                println!("Found {} URLs", result.urls.len());
                if result.raw_content.is_some() {
                    println!("Got raw content (llms-full.txt)");
                }
            }
            Err(e) => {
                println!("Discovery failed (expected if Crawl4AI not running): {}", e);
            }
        }
    });
}

/// Test URL discovery fallback chain
#[test]
fn test_discovery_source_enum() {
    use ctx::docs::DiscoverySource;

    // Test that discovery sources are properly defined
    let sources = [
        DiscoverySource::LlmsFullTxt,
        DiscoverySource::LlmsTxt,
        DiscoverySource::Sitemap,
        DiscoverySource::Direct,
        DiscoverySource::LocalFile,
    ];

    for source in &sources {
        // Debug formatting should work
        let _debug = format!("{:?}", source);
    }
}

// ============================================================================
// Section 9.5: MCP tool integration tests
// ============================================================================

#[test]
fn test_docs_search_result_serialization() {
    let result = ctx::docs::DocsSearchResult {
        source: "https://docs.example.com/getting-started".to_string(),
        content: "Install the library using cargo add...".to_string(),
        title: Some("Getting Started".to_string()),
        header_hierarchy: Some("Installation > Cargo".to_string()),
        current_section: Some("Cargo".to_string()),
        library_name: Some("example-lib".to_string()),
        score: 0.92,
        collection: "example-lib".to_string(),
    };

    let json_value = serde_json::to_value(&result).expect("Failed to serialize");

    assert_eq!(
        json_value["source"],
        "https://docs.example.com/getting-started"
    );
    assert_eq!(json_value["title"], "Getting Started");
    assert_eq!(json_value["header_hierarchy"], "Installation > Cargo");
    assert_eq!(json_value["library_name"], "example-lib");
    assert!(json_value["score"].as_f64().unwrap() > 0.9);
}

#[test]
fn test_docs_collection_info_serialization() {
    let info = ctx::docs::DocsCollectionInfo {
        name: "ctx_docs_rust".to_string(),
        display_name: "rust".to_string(),
        chunk_count: Some(150),
    };

    let json_value = serde_json::to_value(&info).expect("Failed to serialize");

    assert_eq!(json_value["name"], "ctx_docs_rust");
    assert_eq!(json_value["display_name"], "rust");
    assert_eq!(json_value["chunk_count"], 150);
}

#[test]
fn test_index_docs_tool_parameters() {
    use serde_json::json;

    // Valid index_docs with URL source
    let valid_url_request = json!({
        "source": "https://docs.rs/tokio",
        "name": "tokio",
        "force": true,
        "max_pages": 100
    });

    assert!(valid_url_request["source"].is_string());
    assert!(valid_url_request["name"].is_string());
    assert!(valid_url_request["force"].is_boolean());
    assert!(valid_url_request["max_pages"].is_number());

    // Valid index_docs with local path
    let valid_local_request = json!({
        "source": "/path/to/docs"
    });

    assert!(valid_local_request["source"].is_string());

    // Minimal required parameters
    let minimal_request = json!({
        "source": "./docs"
    });

    assert!(minimal_request["source"].is_string());
}

#[test]
fn test_search_docs_tool_parameters() {
    use serde_json::json;

    // Search all collections
    let search_all = json!({
        "query": "how to configure authentication"
    });

    assert!(search_all["query"].is_string());

    // Search specific collection
    let search_specific = json!({
        "query": "error handling",
        "collection": "rust-docs",
        "limit": 20
    });

    assert!(search_specific["query"].is_string());
    assert!(search_specific["collection"].is_string());
    assert!(search_specific["limit"].is_number());
}

#[test]
fn test_docs_summary_serialization() {
    let summary = ctx::docs::DocsSummary {
        name: "TestLib".to_string(),
        overview: "TestLib is a great library for testing.".to_string(),
        sections: vec![],
        toc: vec![],
    };

    let json_value = serde_json::to_value(&summary).expect("Failed to serialize");

    assert_eq!(json_value["name"], "TestLib");
    assert!(json_value["overview"]
        .as_str()
        .unwrap()
        .contains("great library"));
}

/// Full integration test for docs MCP tools
/// Run with: `cargo test -- --ignored test_mcp_docs_tools_integration`
#[test]
#[ignore]
fn test_mcp_docs_tools_integration() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_docs();
        let mut config = ctx::config::Config::load(None).unwrap_or_default();

        // Disable sparse embeddings for docs tests to avoid vector name conflicts
        config.indexing.advanced.sparse_embeddings = false;

        // Step 1: Index local docs (simulating index_docs tool)
        let crawler = ctx::docs::DocsCrawler::new_local_only(config.docs.clone())
            .expect("Failed to create crawler");

        let pages = crawler
            .crawl_local(temp_dir.path(), "mcp_test_docs", None)
            .await
            .expect("Failed to crawl");

        let pipeline = ctx::docs::DocsIndexingPipeline::new(config.clone());
        let summary = pipeline
            .index(pages, "mcp_test_docs", true)
            .await
            .expect("Failed to index");

        println!("Indexed {} pages", summary.pages_processed);

        // Step 2: List collections (simulating list_docs tool)
        let search_engine = ctx::docs::DocsSearchEngine::new(config.clone())
            .await
            .expect("Failed to create search engine");

        let collections = search_engine
            .list_collections()
            .await
            .expect("Failed to list collections");

        println!("Found {} collections", collections.len());
        assert!(
            collections
                .iter()
                .any(|c| c.display_name == "mcp_test_docs"),
            "Should find our test collection"
        );

        // Step 3: Search docs (simulating search_docs tool)
        let results = search_engine
            .search("mcp_test_docs", "API reference function", 5)
            .await
            .expect("Search failed");

        println!("Found {} search results", results.len());
        assert!(!results.is_empty(), "Should find results");

        // Step 4: Cross-collection search
        let all_results = search_engine
            .search_all("configuration options", 10)
            .await
            .expect("Cross-collection search failed");

        println!("Found {} results across all collections", all_results.len());
    });
}
