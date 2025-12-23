//! ctx-docs: Docs plugin for ctx
//!
//! This library provides documentation management capabilities:
//! - Index documentation from URLs or local paths
//! - Search indexed documentation
//! - Generate comprehensive summaries
//! - Generate documentation with AI (docgen)
//!
//! # Example
//!
//! ```no_run
//! use ctx_docs::commands;
//!
//! # async fn example() -> anyhow::Result<()> {
//! // Index documentation from a URL
//! commands::index_docs("https://docs.rs/tokio/latest/tokio/", "tokio-docs").await?;
//!
//! // Search indexed documentation
//! let results = commands::search_docs("tokio-docs", "spawn blocking", 10).await?;
//!
//! // Generate a summary
//! let summary = commands::summarize_docs("tokio-docs").await?;
//! # Ok(())
//! # }
//! ```

pub mod commands;

// Re-export docs types from ctx for convenience
pub use ctx::docs::{
    CrawlProgress, DocPage, DocsCrawler, DocsIndexingPipeline, DocsIndexingSummary, DocsMetadata,
    DocsSearchEngine, DocsSearchResult, DocsSummarizer, DocsSummary,
};

