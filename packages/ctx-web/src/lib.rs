//! ctx-web: Web plugin for ctx
//!
//! This library provides web search and research capabilities:
//! - Search the web using SearXNG
//! - Deep research with multi-query synthesis
//! - Web content crawling via Crawl4AI
//!
//! # Example
//!
//! ```no_run
//! use ctx_web::commands;
//!
//! # async fn example() -> anyhow::Result<()> {
//! // Perform a web search
//! let results = commands::web_search("rust async patterns", false, None).await?;
//!
//! // Conduct deep research
//! let report = commands::research("how to implement a web crawler in rust").await?;
//! # Ok(())
//! # }
//! ```

pub mod commands;

// Re-export web types from ctx for convenience
pub use ctx::web::{
    CodeReference, CrawledPage, Crawl4AIClient, ProgressCallback, ResearchEngine, ResearchReport,
    ResearchSection, SearXNGClient, SessionManager, TaskItem, TaskStatus, WebSearchAnswer,
    WebSearchEngine, WebSearchResult, WebSession, WebSessionConfig, WebSource,
};
