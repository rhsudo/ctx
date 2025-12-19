//! Web search and research module
//!
//! This module provides web-augmented RAG capabilities:
//! - Search the web using SearXNG and convert results to markdown via Crawl4AI
//! - Index web content through the existing pipeline
//! - Synthesize answers using both code and web knowledge

mod client;
mod models;
mod research;
mod search;
mod session;

pub use client::{Crawl4AIClient, SearXNGClient};
pub use models::{
    CodeReference, CrawledPage, ResearchReport, ResearchSection, WebSearchAnswer, WebSearchResult,
    WebSession, WebSessionConfig, WebSource,
};
pub use research::ResearchEngine;
pub use search::{ProgressCallback, WebSearchEngine};
pub use session::{SessionManager, TaskItem, TaskStatus};
