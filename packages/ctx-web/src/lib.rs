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
//! use ctx_web::WebSearchEngine;
//! use ctx_core::config::Config;
//!
//! # async fn example() -> anyhow::Result<()> {
//! let config = Config::load(None)?;
//! let engine = WebSearchEngine::new(config)?;
//! // Perform a web search...
//! # Ok(())
//! # }
//! ```

mod client;
mod models;
mod research;
mod search;
mod session;

pub mod commands;

pub use client::{Crawl4AIClient, SearXNGClient};
pub use models::{
    CodeReference, CrawledPage, ResearchReport, ResearchSection, WebSearchAnswer, WebSearchResult,
    WebSession, WebSessionConfig, WebSource,
};
pub use research::ResearchEngine;
pub use search::{ProgressCallback, WebSearchEngine};
pub use session::{SessionManager, TaskItem, TaskStatus};
