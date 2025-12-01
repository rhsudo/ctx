//! Basic usage example for the indexer
//!
//! This example demonstrates how to:
//! 1. Create a configuration
//! 2. Discover files in a directory
//! 3. Index a codebase (requires Qdrant and embedding endpoint)
//! 4. Search the indexed codebase
//!
//! # Running this example
//!
//! First, start Qdrant:
//! ```bash
//! make qdrant-start
//! ```
//!
//! Then set your OpenAI API key or configure a local endpoint:
//! ```bash
//! export OPENAI_API_KEY="your-key"
//! ```
//!
//! Run the example:
//! ```bash
//! cargo run --example basic_usage -- /path/to/index
//! ```

use indexer::config::Config;
use indexer::indexer::{FileDiscovery, IndexingPipeline};
use indexer::search::{format_results, SearchEngine};
use std::env;
use std::path::Path;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Initialize logging
    tracing_subscriber::fmt()
        .with_env_filter("info")
        .init();

    // Get path from command line args
    let args: Vec<String> = env::args().collect();
    let path = args.get(1).map(|s| s.as_str()).unwrap_or(".");

    println!("=== Indexer Basic Usage Example ===\n");

    // Load or create default configuration
    let config = Config::default();
    println!("Configuration:");
    println!("  Embedding model: {}", config.embedding.model);
    println!("  Vector size: {}", config.embedding.vector_size);
    println!("  Qdrant URL: {}", config.qdrant.url);
    println!("  Chunk size: {}", config.indexing.chunk_size);
    println!();

    // Step 1: File Discovery
    println!("Step 1: Discovering files in '{}'...", path);
    let discovery = FileDiscovery::new(config.indexing.clone());
    let files = discovery.discover(Path::new(path))?;
    println!("  Found {} files to index", files.len());

    if files.is_empty() {
        println!("\nNo files found matching the configured patterns.");
        println!("Patterns: {:?}", config.indexing.file_patterns);
        return Ok(());
    }

    // Show some discovered files
    println!("\n  Sample files:");
    for file in files.iter().take(5) {
        println!("    - {}", file.display());
    }
    if files.len() > 5 {
        println!("    ... and {} more", files.len() - 5);
    }
    println!();

    // Step 2: Index the codebase
    println!("Step 2: Indexing codebase...");
    println!("  (This requires Qdrant to be running and an embedding endpoint)");

    let index_name = Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("example");

    let pipeline = IndexingPipeline::new(config.clone());

    match pipeline.index(Path::new(path), index_name, true).await {
        Ok(summary) => {
            println!("\n  Indexing complete!");
            println!("    Files processed: {}", summary.files_processed);
            println!("    Chunks created: {}", summary.chunks_created);
            println!("    Duration: {:.2}s", summary.duration_secs);

            if !summary.errors.is_empty() {
                println!("\n  Errors ({}):", summary.errors.len());
                for error in summary.errors.iter().take(3) {
                    println!("    - {}", error);
                }
            }
        }
        Err(e) => {
            println!("\n  Indexing failed: {}", e);
            println!("  Make sure Qdrant is running and your embedding endpoint is configured.");
            return Ok(());
        }
    }

    // Step 3: Search
    println!("\nStep 3: Searching...");
    let search_engine = SearchEngine::new(config).await?;

    // Example searches
    let queries = ["main function", "error handling", "configuration"];

    for query in queries {
        println!("\n  Query: '{}'", query);

        match search_engine.search(index_name, query, 3).await {
            Ok(results) => {
                if results.is_empty() {
                    println!("    No results found.");
                } else {
                    println!("    Found {} results:", results.len());
                    for result in &results {
                        println!(
                            "      - {} (lines {}-{}) score: {:.3}",
                            result.file_path, result.start_line, result.end_line, result.score
                        );
                    }
                }
            }
            Err(e) => {
                println!("    Search failed: {}", e);
            }
        }
    }

    println!("\n=== Example complete ===");
    Ok(())
}

