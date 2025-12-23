//! Data models for documentation knowledge base

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// A crawled documentation page
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocPage {
    /// URL or file path of the page
    pub source: String,

    /// Page title extracted from content
    pub title: Option<String>,

    /// Markdown content of the page
    pub content: String,

    /// Header hierarchy for context (e.g., ["Getting Started", "Installation"])
    pub headers: Vec<String>,

    /// Metadata about the documentation
    pub metadata: DocsMetadata,

    /// When the page was crawled/indexed
    pub crawled_at: DateTime<Utc>,
}

/// Metadata about a documentation source
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DocsMetadata {
    /// Name of the library/project (e.g., "swiftide")
    pub library_name: Option<String>,

    /// Version of the documentation
    pub version: Option<String>,

    /// Section of the documentation (e.g., "API Reference", "Guide")
    pub section: Option<String>,

    /// Language if applicable
    pub language: Option<String>,
}

/// Progress tracking for crawl operations
#[derive(Debug, Clone)]
pub struct CrawlProgress {
    /// Total URLs/files to process
    pub total: usize,

    /// Number completed (success + failure)
    pub completed: usize,

    /// Number of successful crawls
    pub successful: usize,

    /// Number of failed crawls
    pub failed: usize,

    /// Current URL/file being processed
    pub current: Option<String>,
}

impl CrawlProgress {
    pub fn new(total: usize) -> Self {
        Self {
            total,
            completed: 0,
            successful: 0,
            failed: 0,
            current: None,
        }
    }

    pub fn percentage(&self) -> f64 {
        if self.total == 0 {
            100.0
        } else {
            (self.completed as f64 / self.total as f64) * 100.0
        }
    }

    pub fn record_success(&mut self) {
        self.completed += 1;
        self.successful += 1;
    }

    pub fn record_failure(&mut self) {
        self.completed += 1;
        self.failed += 1;
    }
}

/// A parsed entry from llms.txt
#[derive(Debug, Clone)]
pub struct LlmsTxtEntry {
    /// URL to the documentation page
    pub url: String,
}

/// A parsed entry from sitemap.xml
#[derive(Debug, Clone)]
pub struct SitemapEntry {
    /// URL location
    pub loc: String,

    /// Last modification date
    pub lastmod: Option<String>,

    /// Change frequency
    pub changefreq: Option<String>,

    /// Priority
    pub priority: Option<f64>,
}
