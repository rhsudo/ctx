//! Example: Documentation indexing and search
//!
//! This example demonstrates how to:
//! 1. Crawl documentation from a URL or local directory
//! 2. Index the documentation for semantic search
//! 3. Search across indexed documentation
//! 4. Generate summaries of documentation
//!
//! Prerequisites:
//! - Qdrant running (make qdrant-start)
//! - For URL crawling: Crawl4AI running (docker-compose up -d crawl4ai)
//! - OpenAI API key or FastEmbed configured
//!
//! Run with: cargo run --example docs_indexing

use anyhow::Result;
use indexer::config::{Config, DocsConfig};
use indexer::docs::{
    CrawlProgress, DocsCrawler, DocsIndexingPipeline, DocsSearchEngine,
};
use std::env;
use std::path::Path;
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt().with_env_filter("info").init();

    println!("=== Documentation Indexing Example ===\n");

    let config = Config::default();
    let docs_config = DocsConfig::default();

    println!("Configuration:");
    println!("  Chunk size: {} chars", docs_config.chunk_size);
    println!("  Max pages: {}", docs_config.max_pages);
    println!(
        "  Collection prefix: {}",
        &config.qdrant.collection_prefix
    );
    println!();

    let args: Vec<String> = env::args().collect();

    if args.len() < 2 {
        println!("Usage:");
        println!("  cargo run --example docs_indexing -- <source> [name]");
        println!();
        println!("Examples:");
        println!("  # Index local documentation");
        println!("  cargo run --example docs_indexing -- ./docs my-project-docs");
        println!();
        println!("  # Index remote documentation (requires Crawl4AI)");
        println!("  cargo run --example docs_indexing -- https://docs.rs/tokio tokio");
        println!();
        println!("  # Search existing documentation");
        println!("  cargo run --example docs_indexing -- search \"async runtime\"");
        println!();
        println!("  # List indexed collections");
        println!("  cargo run --example docs_indexing -- list");
        return Ok(());
    }

    match args[1].as_str() {
        "list" => list_collections(&config).await?,
        "search" => {
            let query = args.get(2).map(|s| s.as_str()).unwrap_or("getting started");
            search_docs(&config, query).await?;
        }
        source => {
            let name = args
                .get(2)
                .cloned()
                .unwrap_or_else(|| extract_name(source));
            index_docs(&config, &docs_config, source, &name).await?;
        }
    }

    println!("\n=== Example Complete ===");
    Ok(())
}

async fn index_docs(
    config: &Config,
    docs_config: &DocsConfig,
    source: &str,
    name: &str,
) -> Result<()> {
    println!("📚 Indexing documentation: {}", source);
    println!("   Collection name: {}", name);

    let is_url = source.starts_with("http://") || source.starts_with("https://");

    if is_url {
        index_url_docs(config, docs_config, source, name).await
    } else {
        index_local_docs(config, docs_config, source, name).await
    }
}

async fn index_url_docs(
    config: &Config,
    docs_config: &DocsConfig,
    url: &str,
    name: &str,
) -> Result<()> {
    let crawl4ai_url = &config.web.crawl4ai_url;

    let crawler = DocsCrawler::new(docs_config.clone(), crawl4ai_url, 30)?;

    println!("\n🔍 Discovering documentation URLs...");
    println!("   (Checking llms.txt → sitemap.xml → direct crawl)");

    let progress_callback = Arc::new(|progress: &CrawlProgress| {
        let pct = (progress.completed as f64 / progress.total as f64 * 100.0) as u32;
        print!(
            "\r   Progress: {}/{} pages ({}%) - {} successful, {} failed",
            progress.completed, progress.total, pct, progress.successful, progress.failed
        );
        use std::io::Write;
        std::io::stdout().flush().ok();
    });

    let pages = crawler
        .crawl_url(url, name, 5, Some(Box::new(move |p| progress_callback(p))))
        .await?;

    println!("\n\n✓ Crawled {} pages", pages.len());

    if pages.is_empty() {
        println!("⚠️  No pages found to index");
        return Ok(());
    }

    for (i, page) in pages.iter().take(3).enumerate() {
        println!(
            "   {}. {} ({} chars)",
            i + 1,
            page.title.as_deref().unwrap_or(&page.source),
            page.content.len()
        );
    }
    if pages.len() > 3 {
        println!("   ... and {} more pages", pages.len() - 3);
    }

    println!("\n📦 Indexing documentation...");
    let pipeline = DocsIndexingPipeline::new(config.clone());
    let summary = pipeline.index(pages, name, true).await?;

    println!("✓ Indexing complete!");
    println!("   Pages processed: {}", summary.pages_processed);
    println!("   Chunks created: {}", summary.chunks_created);
    println!("   Duration: {:.2}s", summary.duration_secs);

    if !summary.errors.is_empty() {
        println!("\n⚠️  Errors ({}):", summary.errors.len());
        for err in summary.errors.iter().take(3) {
            println!("   - {}", err);
        }
    }

    Ok(())
}

async fn index_local_docs(
    config: &Config,
    docs_config: &DocsConfig,
    path: &str,
    name: &str,
) -> Result<()> {
    let crawler = DocsCrawler::new_local_only(docs_config.clone())?;

    println!("\n🔍 Discovering local documentation files...");

    let pages = crawler.crawl_local(Path::new(path), name, None).await?;

    println!("✓ Found {} documentation files", pages.len());

    if pages.is_empty() {
        println!("⚠️  No documentation files found");
        println!(
            "   Supported extensions: {:?}",
            docs_config.file_patterns
        );
        return Ok(());
    }

    for (i, page) in pages.iter().take(5).enumerate() {
        println!("   {}. {} ({} chars)", i + 1, page.source, page.content.len());
    }
    if pages.len() > 5 {
        println!("   ... and {} more files", pages.len() - 5);
    }

    println!("\n📦 Indexing documentation...");
    let pipeline = DocsIndexingPipeline::new(config.clone());
    let summary = pipeline.index(pages, name, true).await?;

    println!("✓ Indexing complete!");
    println!("   Pages processed: {}", summary.pages_processed);
    println!("   Chunks created: {}", summary.chunks_created);
    println!("   Duration: {:.2}s", summary.duration_secs);

    Ok(())
}

async fn search_docs(config: &Config, query: &str) -> Result<()> {
    println!("🔎 Searching documentation for: \"{}\"", query);

    let search_engine = DocsSearchEngine::new(config.clone()).await?;

    let results = search_engine.search_all(query, 5).await?;

    if results.is_empty() {
        println!("\n   No results found.");
        println!("   Try indexing some documentation first.");
        return Ok(());
    }

    println!("\nFound {} results:\n", results.len());

    for (i, result) in results.iter().enumerate() {
        println!(
            "{}. [{}] {} (score: {:.3})",
            i + 1,
            result.collection,
            result.title.as_deref().unwrap_or("Untitled"),
            result.score
        );

        if let Some(hierarchy) = &result.header_hierarchy {
            println!("   Section: {}", hierarchy);
        }

        let preview: String = result.content.chars().take(200).collect();
        println!("   {}", preview.replace('\n', " "));

        println!("   Source: {}\n", result.source);
    }

    Ok(())
}

async fn list_collections(config: &Config) -> Result<()> {
    println!("📋 Listing documentation collections...\n");

    let search_engine = DocsSearchEngine::new(config.clone()).await?;
    let collections = search_engine.list_collections().await?;

    if collections.is_empty() {
        println!("   No documentation collections found.");
        println!("   Index some documentation to get started.");
        return Ok(());
    }

    println!("Found {} collections:\n", collections.len());

    for collection in &collections {
        println!("  • {}", collection.display_name);
        println!("    Collection: {}", collection.name);
        if let Some(count) = collection.chunk_count {
            println!("    Chunks: {}", count);
        }
        println!();
    }

    Ok(())
}

fn extract_name(source: &str) -> String {
    if source.starts_with("http://") || source.starts_with("https://") {
        // Extract domain from URL without url crate
        source
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .map(|h| h.replace("docs.", "").replace("www.", ""))
            .unwrap_or_else(|| "docs".to_string())
    } else {
        Path::new(source)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("docs")
            .to_string()
    }
}
