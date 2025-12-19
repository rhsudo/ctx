//! Example: Web search using SearXNG and Crawl4AI
//!
//! This example demonstrates how to use the web search functionality
//! to search the web and convert pages to markdown.
//!
//! Prerequisites:
//! - SearXNG running at localhost:8080
//! - Crawl4AI running at localhost:11235
//!
//! Run with: cargo run --example web_search

use anyhow::Result;
use ctx::web::{Crawl4AIClient, SearXNGClient, WebSessionConfig};

#[tokio::main]
async fn main() -> Result<()> {
    // Initialize tracing for debug output
    tracing_subscriber::fmt().with_env_filter("info").init();

    println!("=== Web Search Example ===\n");

    // Create clients
    let searxng = SearXNGClient::new("http://localhost:8080")?;
    let crawl4ai = Crawl4AIClient::new("http://localhost:11235", 30)?;

    // Check service health
    println!("Checking service health...");

    let searxng_healthy = searxng.health_check().await.unwrap_or(false);
    let crawl4ai_healthy = crawl4ai.health_check().await.unwrap_or(false);

    println!(
        "  SearXNG: {}",
        if searxng_healthy {
            "✓ healthy"
        } else {
            "✗ unavailable"
        }
    );
    println!(
        "  Crawl4AI: {}",
        if crawl4ai_healthy {
            "✓ healthy"
        } else {
            "✗ unavailable"
        }
    );

    if !searxng_healthy {
        println!("\n⚠️  SearXNG is not available. Start it with:");
        println!("   docker run -d -p 8080:8080 searxng/searxng");
        return Ok(());
    }

    // Perform a search
    let query = "rust async programming patterns";
    println!("\n📡 Searching for: {}", query);

    let config = WebSessionConfig::default();
    let results = searxng
        .search(query, &config.categories, config.max_results_per_query)
        .await?;

    println!("\nFound {} results:", results.len());
    for (i, result) in results.iter().enumerate() {
        println!("\n{}. {} (score: {:.2})", i + 1, result.title, result.score);
        println!("   URL: {}", result.url);
        if !result.content.is_empty() {
            let snippet: String = result.content.chars().take(100).collect();
            println!("   {}", snippet);
        }
    }

    // Crawl the first result (if available and Crawl4AI is healthy)
    if crawl4ai_healthy && !results.is_empty() {
        let url = &results[0].url;
        println!("\n📄 Crawling first result: {}", url);

        let page = crawl4ai.crawl_to_markdown(url).await?;

        if page.success {
            println!("\n✓ Successfully crawled!");
            if let Some(title) = &page.title {
                println!("  Title: {}", title);
            }
            println!("  Markdown length: {} chars", page.markdown.len());

            // Show first 500 chars of markdown
            if !page.markdown.is_empty() {
                println!("\n--- Markdown Preview ---");
                let preview: String = page.markdown.chars().take(500).collect();
                println!("{}", preview);
                if page.markdown.len() > 500 {
                    println!("\n... ({} more characters)", page.markdown.len() - 500);
                }
            }
        } else {
            println!("\n✗ Crawl failed: {:?}", page.error);
        }
    } else if !crawl4ai_healthy {
        println!("\n⚠️  Crawl4AI is not available. Start it with:");
        println!("   docker run -d -p 11235:11235 unclecode/crawl4ai");
    }

    println!("\n=== Example Complete ===");
    Ok(())
}
