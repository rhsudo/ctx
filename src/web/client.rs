//! HTTP clients for SearXNG and Crawl4AI APIs

use anyhow::{Context, Result};
use rand::prelude::*;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;

use super::models::{CrawledPage, WebSearchResult};

/// Pool of realistic browser User-Agent strings to rotate through
const USER_AGENTS: &[&str] = &[
    // Chrome on Windows
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/129.0.0.0 Safari/537.36",
    // Chrome on macOS
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36",
    // Firefox on Windows
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:132.0) Gecko/20100101 Firefox/132.0",
    // Firefox on macOS
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:133.0) Gecko/20100101 Firefox/133.0",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:132.0) Gecko/20100101 Firefox/132.0",
    // Safari on macOS
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.6 Safari/605.1.15",
    // Edge on Windows
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36 Edg/130.0.0.0",
    // Chrome on Linux
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36",
    // Firefox on Linux
    "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0",
    "Mozilla/5.0 (X11; Ubuntu; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0",
];

/// Get a random User-Agent string from the pool
fn random_user_agent() -> &'static str {
    let mut rng = rand::rng();
    USER_AGENTS.choose(&mut rng).unwrap_or(&USER_AGENTS[0])
}

/// Client for SearXNG search API
pub struct SearXNGClient {
    client: Client,
    base_url: String,
}

impl SearXNGClient {
    /// Create a new SearXNG client
    pub fn new(base_url: &str) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .build()?;

        Ok(Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
        })
    }

    /// Search using SearXNG API
    pub async fn search(
        &self,
        query: &str,
        categories: &[String],
        max_results: usize,
    ) -> Result<Vec<WebSearchResult>> {
        let categories_str = categories.join(",");

        let url = format!(
            "{}/search?q={}&format=json&categories={}",
            self.base_url,
            urlencoding::encode(query),
            urlencoding::encode(&categories_str)
        );

        let user_agent = random_user_agent();
        tracing::debug!("SearXNG request: {} (UA: {})", url, user_agent);

        let response = self
            .client
            .get(&url)
            .header("User-Agent", user_agent)
            .header("Accept", "application/json, text/html,*/*")
            .header("Accept-Language", "en-US,en;q=0.9")
            .send()
            .await
            .context("Failed to send request to SearXNG")?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            anyhow::bail!("SearXNG returned error {}: {}", status, body);
        }

        let result: SearXNGResponse = response
            .json()
            .await
            .context("Failed to parse SearXNG response")?;

        let results: Vec<WebSearchResult> = result
            .results
            .into_iter()
            .take(max_results)
            .map(|r| WebSearchResult {
                url: r.url,
                title: r.title,
                content: r.content.unwrap_or_default(),
                engine: r.engine,
                score: r.score.unwrap_or(0.5),
                category: r.category,
            })
            .collect();

        tracing::info!("SearXNG returned {} results for: {}", results.len(), query);
        Ok(results)
    }

    /// Check if the SearXNG service is available
    pub async fn health_check(&self) -> Result<bool> {
        let url = format!("{}/healthz", self.base_url);

        match self.client.get(&url).send().await {
            Ok(response) => Ok(response.status().is_success()),
            Err(_) => {
                // Try a simple search as fallback health check
                let url = format!("{}/search?q=test&format=json", self.base_url);
                match self.client.get(&url).send().await {
                    Ok(response) => Ok(response.status().is_success()),
                    Err(_) => Ok(false),
                }
            }
        }
    }
}

/// SearXNG API response structure
#[derive(Debug, Deserialize)]
struct SearXNGResponse {
    results: Vec<SearXNGResult>,
}

/// Individual result from SearXNG
#[derive(Debug, Deserialize)]
struct SearXNGResult {
    url: String,
    title: String,
    content: Option<String>,
    engine: Option<String>,
    score: Option<f64>,
    category: Option<String>,
}

/// Client for Crawl4AI content extraction API
#[derive(Clone)]
pub struct Crawl4AIClient {
    client: Client,
    base_url: String,
    timeout_secs: u64,
}

impl Crawl4AIClient {
    /// Create a new Crawl4AI client
    pub fn new(base_url: &str, timeout_secs: u64) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(timeout_secs + 10)) // Add buffer for network
            .build()?;

        Ok(Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            timeout_secs,
        })
    }

    /// Convert a URL to markdown using Crawl4AI
    pub async fn crawl_to_markdown(&self, url: &str) -> Result<CrawledPage> {
        let request = Crawl4AIRequest {
            urls: vec![url.to_string()],
            word_count_threshold: Some(10),
            bypass_cache: Some(false),
        };

        let api_url = format!("{}/crawl", self.base_url);
        tracing::debug!("Crawl4AI request for: {}", url);

        let response = self
            .client
            .post(&api_url)
            .json(&request)
            .send()
            .await
            .context("Failed to send request to Crawl4AI")?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Ok(CrawledPage {
                url: url.to_string(),
                title: None,
                markdown: String::new(),
                description: None,
                crawled_at: chrono::Utc::now(),
                success: false,
                error: Some(format!("Crawl4AI returned error {}: {}", status, body)),
            });
        }

        let result: Crawl4AIResponse = response
            .json()
            .await
            .context("Failed to parse Crawl4AI response")?;

        // Get the first result (we only sent one URL)
        if let Some(page_result) = result.results.into_iter().next() {
            if page_result.success {
                Ok(CrawledPage {
                    url: url.to_string(),
                    title: page_result.metadata.and_then(|m| m.title),
                    markdown: page_result.markdown.unwrap_or_default(),
                    description: None,
                    crawled_at: chrono::Utc::now(),
                    success: true,
                    error: None,
                })
            } else {
                Ok(CrawledPage {
                    url: url.to_string(),
                    title: None,
                    markdown: String::new(),
                    description: None,
                    crawled_at: chrono::Utc::now(),
                    success: false,
                    error: page_result.error,
                })
            }
        } else {
            Ok(CrawledPage {
                url: url.to_string(),
                title: None,
                markdown: String::new(),
                description: None,
                crawled_at: chrono::Utc::now(),
                success: false,
                error: Some("No result returned from Crawl4AI".to_string()),
            })
        }
    }

    /// Crawl multiple URLs concurrently
    pub async fn crawl_batch(&self, urls: &[String], max_concurrent: usize) -> Vec<CrawledPage> {
        use futures::stream::{self, StreamExt};

        let urls_owned: Vec<String> = urls.to_vec();

        let results: Vec<CrawledPage> = stream::iter(urls_owned)
            .map(|url| {
                let url_clone = url.clone();
                async move {
                    self.crawl_to_markdown(&url_clone).await.unwrap_or_else(|e| {
                        CrawledPage {
                            url: url_clone,
                            title: None,
                            markdown: String::new(),
                            description: None,
                            crawled_at: chrono::Utc::now(),
                            success: false,
                            error: Some(e.to_string()),
                        }
                    })
                }
            })
            .buffer_unordered(max_concurrent)
            .collect()
            .await;

        results
    }

    /// Check if the Crawl4AI service is available
    pub async fn health_check(&self) -> Result<bool> {
        let url = format!("{}/health", self.base_url);

        match self.client.get(&url).send().await {
            Ok(response) => Ok(response.status().is_success()),
            Err(_) => Ok(false),
        }
    }

    /// Get the base URL for this client
    pub fn get_base_url(&self) -> String {
        self.base_url.clone()
    }

    /// Get the timeout in seconds for this client
    pub fn get_timeout_secs(&self) -> u64 {
        self.timeout_secs
    }
}

/// Crawl4AI API request structure
#[derive(Debug, Serialize)]
struct Crawl4AIRequest {
    urls: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    word_count_threshold: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bypass_cache: Option<bool>,
}

/// Crawl4AI API response structure
#[derive(Debug, Deserialize)]
struct Crawl4AIResponse {
    results: Vec<Crawl4AIResult>,
}

/// Individual result from Crawl4AI
#[derive(Debug, Deserialize)]
struct Crawl4AIResult {
    success: bool,
    markdown: Option<String>,
    metadata: Option<Crawl4AIMetadata>,
    error: Option<String>,
}

/// Metadata from Crawl4AI
#[derive(Debug, Deserialize)]
struct Crawl4AIMetadata {
    title: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_searxng_client_creation() {
        let client = SearXNGClient::new("http://localhost:8080");
        assert!(client.is_ok());
    }

    #[test]
    fn test_crawl4ai_client_creation() {
        let client = Crawl4AIClient::new("http://localhost:11235", 30);
        assert!(client.is_ok());
    }
}
