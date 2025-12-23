//! ctx-docs: Documentation plugin for ctx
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
//! # Ok(())
//! # }
//! ```

pub mod crawler;
mod discovery;
mod indexer;
mod models;
mod search;
mod summarizer;
pub mod docgen;

pub mod commands;

pub use crawler::{DocsCrawler, ProgressCallback};
pub use discovery::{DiscoveryResult, DiscoverySource, DocsDiscovery};
pub use indexer::{DocsIndexingPipeline, DocsIndexingSummary};
pub use models::{CrawlProgress, DocPage, DocsMetadata, LlmsTxtEntry, SitemapEntry};
pub use search::{format_docs_results, DocsCollectionInfo, DocsSearchEngine, DocsSearchResult};
pub use summarizer::{DocsSummarizer, DocsSummary};
