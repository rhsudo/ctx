//! High-level commands for documentation operations
//!
//! This module provides the command implementations for the ctx-docs CLI
//! and MCP server.

use crate::{
    docgen::{DocgenEngine, EnhancedSection, GeneratedSection},
    DocsCrawler, DocsIndexingPipeline, DocsSearchEngine, DocsSearchResult, DocsSummarizer,
    DocsSummary,
};
use anyhow::{Context, Result};
use ctx_core::config::Config;
use ctx_search::SearchEngine;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Index documentation from a URL or local path
pub async fn index_docs(source: &str, collection_name: &str) -> Result<IndexDocsResult> {
    let config = Config::load(None)?;

    // Create crawler with proper parameters
    let crawler = DocsCrawler::new(
        config.docs.clone(),
        &config.web.crawl4ai_url,
        config.web.crawl_timeout_secs,
    )?;

    // Crawl the documentation (handles discovery internally)
    let pages = crawler.crawl_url(source, collection_name, 5, None).await?;

    // Index the documentation
    let pipeline = DocsIndexingPipeline::new(config);
    let summary = pipeline.index(pages, collection_name, false).await?;

    Ok(IndexDocsResult {
        collection_name: collection_name.to_string(),
        source: source.to_string(),
        pages_indexed: summary.pages_processed,
        chunks_created: summary.chunks_created,
    })
}

/// Search indexed documentation
pub async fn search_docs(
    collection_name: &str,
    query: &str,
    limit: usize,
) -> Result<SearchDocsResult> {
    let config = Config::load(None)?;
    let engine = DocsSearchEngine::new(config).await?;

    let results = engine.search(collection_name, query, limit).await?;
    let count = results.len();

    Ok(SearchDocsResult {
        collection_name: collection_name.to_string(),
        query: query.to_string(),
        results,
        count,
    })
}

/// List indexed documentation collections
pub async fn list_docs() -> Result<ListDocsResult> {
    let config = Config::load(None)?;
    let engine = DocsSearchEngine::new(config).await?;

    let collections = engine.list_collections().await?;

    Ok(ListDocsResult {
        collections: collections
            .into_iter()
            .map(|c| DocsCollectionInfo {
                name: c.display_name,
                page_count: c.chunk_count.unwrap_or(0),
            })
            .collect(),
    })
}

/// Generate a summary of indexed documentation
pub async fn summarize_docs(collection_name: &str) -> Result<SummarizeDocsResult> {
    let config = Config::load(None)?;
    let summarizer = DocsSummarizer::new(config).await?;

    let summary = summarizer.summarize(collection_name).await?;

    Ok(SummarizeDocsResult {
        collection_name: collection_name.to_string(),
        summary,
    })
}

/// Result from indexing documentation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexDocsResult {
    pub collection_name: String,
    pub source: String,
    pub pages_indexed: u64,
    pub chunks_created: u64,
}

/// Result from searching documentation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchDocsResult {
    pub collection_name: String,
    pub query: String,
    pub results: Vec<DocsSearchResult>,
    pub count: usize,
}

/// Documentation collection info
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocsCollectionInfo {
    pub name: String,
    pub page_count: u64,
}

/// Result from listing documentation collections
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListDocsResult {
    pub collections: Vec<DocsCollectionInfo>,
}

/// Result from summarizing documentation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SummarizeDocsResult {
    pub collection_name: String,
    pub summary: DocsSummary,
}

/// Generate documentation for an indexed codebase
pub async fn generate_docs(
    index: &str,
    output: &str,
    sections: Option<Vec<String>>,
    force: bool,
    dry_run: bool,
    verbose: bool,
) -> Result<GenerateDocsResult> {
    let config = Config::load(None)?;

    let chat_config = config
        .chat
        .clone()
        .context("generate_docs requires a [chat] section in config")?;

    let search_engine = SearchEngine::new(config).await?;
    let search_engine = Arc::new(search_engine);

    let mut engine = DocgenEngine::new(
        chat_config,
        search_engine,
        index.to_string(),
        verbose,
        force,
        dry_run,
    )?;

    let result = engine.generate(output, sections).await?;

    Ok(GenerateDocsResult {
        output_path: result.output_path,
        sections_generated: result.sections_generated,
        sections_enhanced: result.sections_enhanced,
        total_word_count: result.total_word_count,
        dry_run,
    })
}

/// Result from generating documentation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenerateDocsResult {
    pub output_path: String,
    pub sections_generated: Vec<GeneratedSection>,
    pub sections_enhanced: Vec<EnhancedSection>,
    pub total_word_count: usize,
    pub dry_run: bool,
}
