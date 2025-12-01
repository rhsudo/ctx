//! Multi-collection search example
//!
//! This example demonstrates how to:
//! 1. Discover available indexes
//! 2. Search across multiple collections
//! 3. Merge and rank results from different indexes
//!
//! # Running this example
//!
//! First, index some codebases:
//! ```bash
//! indexer index /path/to/project-a --name project-a
//! indexer index /path/to/project-b --name project-b
//! ```
//!
//! Then run:
//! ```bash
//! cargo run --example multi_collection_search
//! ```

use indexer::config::Config;
use indexer::search::SearchEngine;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Initialize logging
    tracing_subscriber::fmt()
        .with_env_filter("info")
        .init();

    println!("=== Multi-Collection Search Example ===\n");

    // Load configuration
    let config = Config::load(None)?;
    println!("Configuration loaded:");
    println!("  Qdrant URL: {}", config.qdrant.url);
    println!("  Collection prefix: {}", config.qdrant.collection_prefix);
    println!();

    // Create search engine
    println!("Connecting to Qdrant...");
    let search_engine = match SearchEngine::new(config).await {
        Ok(engine) => engine,
        Err(e) => {
            eprintln!("Failed to connect to Qdrant: {}", e);
            eprintln!("\nMake sure Qdrant is running:");
            eprintln!("  make qdrant-start");
            return Ok(());
        }
    };
    println!("Connected successfully!\n");

    // Step 1: Discover available indexes
    println!("Step 1: Discovering available indexes...");
    let indexes = search_engine.discover_indexes().await?;

    if indexes.is_empty() {
        println!("  No indexes found. Please index some codebases first:");
        println!("    indexer index /path/to/project --name my-project");
        return Ok(());
    }

    println!("  Found {} indexes:", indexes.len());
    for idx in &indexes {
        println!("    - {}", idx);
    }
    println!();

    // Step 2: Search across all collections
    println!("Step 2: Searching across all collections...\n");

    let queries = [
        "error handling and exception management",
        "authentication and authorization",
        "database connection and queries",
    ];

    for query in queries {
        println!("Query: \"{}\"", query);

        let results = search_engine
            .search_multi(&indexes, query, 3)
            .await?;

        if results.is_empty() {
            println!("  No results found.\n");
            continue;
        }

        println!("  Found {} results across collections:", results.len());
        for (i, result) in results.iter().take(5).enumerate() {
            println!(
                "  {}. [{}] {} (lines {}-{}) score: {:.3}",
                i + 1,
                result.collection,
                result.result.file_path,
                result.result.start_line,
                result.result.end_line,
                result.result.score
            );
        }
        println!();
    }

    // Step 3: List all collections with types
    println!("Step 3: Listing all collections with types...");
    let all_collections = search_engine.list_collections(None).await?;

    println!("  Available collections:");
    for coll in &all_collections {
        println!(
            "    - {} ({:?}) -> index: {}",
            coll.name, coll.collection_type, coll.index_name
        );
    }

    println!("\n=== Example complete ===");
    Ok(())
}

