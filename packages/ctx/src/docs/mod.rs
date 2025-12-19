//! Documentation knowledge base module
//!
//! This module provides functionality for:
//! - Crawling and indexing documentation from local paths or URLs
//! - Discovering documentation via llms.txt, sitemap.xml, or direct crawl
//! - Searching indexed documentation
//! - Generating comprehensive summaries

pub mod crawler;
mod discovery;
mod indexer;
mod models;
mod search;
mod summarizer;

pub use crawler::{DocsCrawler, ProgressCallback};
pub use discovery::{DiscoveryResult, DiscoverySource, DocsDiscovery};
pub use indexer::{DocsIndexingPipeline, DocsIndexingSummary};
pub use models::{CrawlProgress, DocPage, DocsMetadata};
pub use search::{format_docs_results, DocsCollectionInfo, DocsSearchEngine, DocsSearchResult};
pub use summarizer::{DocsSummarizer, DocsSummary};
