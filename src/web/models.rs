//! Data models for web search and research

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// A search result from SearXNG
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSearchResult {
    /// Result URL
    pub url: String,
    /// Page title
    pub title: String,
    /// Snippet/description
    pub content: String,
    /// Search engine that returned this result
    pub engine: Option<String>,
    /// Relevance score (0.0-1.0)
    pub score: f64,
    /// Category of the result
    pub category: Option<String>,
}

/// A crawled and converted web page
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrawledPage {
    /// Original URL
    pub url: String,
    /// Page title
    pub title: Option<String>,
    /// Converted markdown content
    pub markdown: String,
    /// Page description/meta
    pub description: Option<String>,
    /// Crawl timestamp
    pub crawled_at: DateTime<Utc>,
    /// Whether the crawl was successful
    pub success: bool,
    /// Error message if crawl failed
    pub error: Option<String>,
}

/// Configuration for a web session
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSessionConfig {
    /// Maximum number of results per search query
    pub max_results_per_query: usize,
    /// Maximum concurrent crawls
    pub max_concurrent_crawls: usize,
    /// Crawl timeout in seconds
    pub crawl_timeout_secs: u64,
    /// Minimum relevance threshold for including results
    pub relevance_threshold: f64,
    /// Search categories to use
    pub categories: Vec<String>,
    /// Whether to persist the collection after session
    pub persist: bool,
}

impl Default for WebSessionConfig {
    fn default() -> Self {
        Self {
            max_results_per_query: 10,
            max_concurrent_crawls: 5,
            crawl_timeout_secs: 30,
            relevance_threshold: 0.3,
            categories: vec!["general".to_string(), "it".to_string()],
            persist: false,
        }
    }
}

/// A web search/research session
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSession {
    /// Unique session ID
    pub id: String,
    /// Session start time
    pub started_at: DateTime<Utc>,
    /// Original query or research topic
    pub topic: String,
    /// Search queries executed
    pub queries: Vec<String>,
    /// URLs crawled
    pub crawled_urls: Vec<String>,
    /// Ephemeral collection name for this session
    pub collection_name: String,
    /// Session configuration
    pub config: WebSessionConfig,
}

impl WebSession {
    /// Create a new session with a unique ID
    pub fn new(topic: &str, config: WebSessionConfig) -> Self {
        let id = uuid::Uuid::new_v4().to_string();
        let collection_name = format!("web_session_{}", &id[..8]);

        Self {
            id,
            started_at: Utc::now(),
            topic: topic.to_string(),
            queries: Vec::new(),
            crawled_urls: Vec::new(),
            collection_name,
            config,
        }
    }

    /// Add a query to the session
    pub fn add_query(&mut self, query: &str) {
        if !self.queries.contains(&query.to_string()) {
            self.queries.push(query.to_string());
        }
    }

    /// Add a crawled URL to the session
    pub fn add_crawled_url(&mut self, url: &str) {
        if !self.crawled_urls.contains(&url.to_string()) {
            self.crawled_urls.push(url.to_string());
        }
    }

    /// Check if a URL has already been crawled
    pub fn is_crawled(&self, url: &str) -> bool {
        self.crawled_urls.contains(&url.to_string())
    }
}

/// Search answer combining web and code knowledge
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSearchAnswer {
    /// The synthesized answer
    pub answer: String,
    /// Web sources used
    pub web_sources: Vec<WebSource>,
    /// Code references used (if code index was included)
    pub code_references: Vec<CodeReference>,
    /// Search queries used
    pub queries_used: Vec<String>,
}

/// A web source reference
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSource {
    /// Source URL
    pub url: String,
    /// Page title
    pub title: String,
    /// Relevant excerpt
    pub excerpt: String,
}

/// A code reference from the local index
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeReference {
    /// File path
    pub file_path: String,
    /// Start line
    pub start_line: u32,
    /// End line
    pub end_line: u32,
    /// Code content
    pub content: String,
}

/// Research report from comprehensive investigation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchReport {
    /// Research topic
    pub topic: String,
    /// Executive summary
    pub summary: String,
    /// Detailed findings organized by section
    pub sections: Vec<ResearchSection>,
    /// All web sources consulted
    pub sources: Vec<WebSource>,
    /// Code references from local index
    pub code_references: Vec<CodeReference>,
    /// Search queries used
    pub queries: Vec<String>,
    /// Coverage assessment (0.0-1.0)
    pub coverage_score: f64,
    /// Session metadata
    pub session_id: String,
    /// Generation timestamp
    pub generated_at: DateTime<Utc>,
}

/// A section in a research report
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchSection {
    /// Section heading
    pub heading: String,
    /// Section content
    pub content: String,
    /// Sources specific to this section
    pub sources: Vec<String>,
}
