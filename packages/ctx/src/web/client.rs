//! HTTP clients for SearXNG and Crawl4AI APIs

use anyhow::{Context, Result};
use rand::prelude::*;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::time::sleep;

use super::models::{CrawledPage, WebSearchResult};

/// Default number of retry attempts for transient failures
const DEFAULT_MAX_RETRIES: u32 = 3;
/// Base delay for exponential backoff (milliseconds)
const BACKOFF_BASE_MS: u64 = 500;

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
        let client = Client::builder().timeout(Duration::from_secs(30)).build()?;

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
    max_retries: u32,
}

/// Categorized error types for better diagnostics
#[derive(Debug, Clone, PartialEq)]
pub enum CrawlErrorKind {
    /// Network connectivity issues
    Network,
    /// HTTP errors (4xx, 5xx)
    HttpError(u16),
    /// Timeout waiting for response
    Timeout,
    /// Parse/deserialization errors
    Parse,
    /// Crawl4AI service reported failure
    CrawlFailed,
    /// No results returned
    #[allow(dead_code)]
    NoResults,
}

impl std::fmt::Display for CrawlErrorKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CrawlErrorKind::Network => write!(f, "network error"),
            CrawlErrorKind::HttpError(code) => write!(f, "HTTP {}", code),
            CrawlErrorKind::Timeout => write!(f, "timeout"),
            CrawlErrorKind::Parse => write!(f, "parse error"),
            CrawlErrorKind::CrawlFailed => write!(f, "crawl failed"),
            CrawlErrorKind::NoResults => write!(f, "no results"),
        }
    }
}

impl CrawlErrorKind {
    /// Whether this error type is potentially retryable
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            CrawlErrorKind::Network
                | CrawlErrorKind::Timeout
                | CrawlErrorKind::HttpError(502)
                | CrawlErrorKind::HttpError(503)
                | CrawlErrorKind::HttpError(504)
                | CrawlErrorKind::HttpError(429)
        )
    }
}

impl Crawl4AIClient {
    /// Create a new Crawl4AI client
    pub fn new(base_url: &str, timeout_secs: u64) -> Result<Self> {
        Self::with_retries(base_url, timeout_secs, DEFAULT_MAX_RETRIES)
    }

    /// Create a new Crawl4AI client with custom retry count
    pub fn with_retries(base_url: &str, timeout_secs: u64, max_retries: u32) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(timeout_secs + 10)) // Add buffer for network
            .build()?;

        Ok(Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            timeout_secs,
            max_retries,
        })
    }

    /// Convert a URL to markdown using Crawl4AI with retry support
    pub async fn crawl_to_markdown(&self, url: &str) -> Result<CrawledPage> {
        let mut last_error: Option<(CrawlErrorKind, String)> = None;

        for attempt in 0..=self.max_retries {
            if attempt > 0 {
                let delay_ms = BACKOFF_BASE_MS * 2u64.pow(attempt - 1);
                tracing::info!(
                    url = url,
                    attempt = attempt + 1,
                    max_retries = self.max_retries,
                    delay_ms = delay_ms,
                    "Retrying crawl after transient failure"
                );
                sleep(Duration::from_millis(delay_ms)).await;
            }

            match self.crawl_to_markdown_once(url).await {
                Ok(page) => {
                    if page.success {
                        if attempt > 0 {
                            tracing::info!(
                                url = url,
                                attempt = attempt + 1,
                                "Crawl succeeded after retry"
                            );
                        }
                        return Ok(page);
                    }

                    let error_kind = if page.error.as_ref().is_some_and(|e| e.contains("timeout")) {
                        CrawlErrorKind::Timeout
                    } else {
                        CrawlErrorKind::CrawlFailed
                    };

                    let error_msg = page
                        .error
                        .clone()
                        .unwrap_or_else(|| "Unknown error".to_string());

                    if error_kind.is_retryable() && attempt < self.max_retries {
                        last_error = Some((error_kind, error_msg));
                        continue;
                    }

                    return Ok(page);
                }
                Err(e) => {
                    let error_kind = categorize_error(&e);
                    let error_msg = e.to_string();

                    tracing::warn!(
                        url = url,
                        attempt = attempt + 1,
                        error_kind = %error_kind,
                        error = %error_msg,
                        "Crawl attempt failed"
                    );

                    if error_kind.is_retryable() && attempt < self.max_retries {
                        last_error = Some((error_kind, error_msg));
                        continue;
                    }

                    return Ok(CrawledPage {
                        url: url.to_string(),
                        title: None,
                        markdown: String::new(),
                        description: None,
                        crawled_at: chrono::Utc::now(),
                        success: false,
                        error: Some(format!("{}: {}", error_kind, error_msg)),
                    });
                }
            }
        }

        let (kind, msg) =
            last_error.unwrap_or((CrawlErrorKind::CrawlFailed, "Unknown error".to_string()));
        Ok(CrawledPage {
            url: url.to_string(),
            title: None,
            markdown: String::new(),
            description: None,
            crawled_at: chrono::Utc::now(),
            success: false,
            error: Some(format!(
                "{}: {} (after {} retries)",
                kind, msg, self.max_retries
            )),
        })
    }

    /// Single crawl attempt without retry logic
    async fn crawl_to_markdown_once(&self, url: &str) -> Result<CrawledPage> {
        let request = Crawl4AIRequest {
            urls: vec![url.to_string()],
            word_count_threshold: Some(10),
            bypass_cache: Some(false),
        };

        let api_url = format!("{}/crawl", self.base_url);

        tracing::debug!(
            url = url,
            api_url = api_url,
            word_count_threshold = 10,
            "Sending Crawl4AI request"
        );

        let response = self
            .client
            .post(&api_url)
            .json(&request)
            .send()
            .await
            .context("Failed to send request to Crawl4AI")?;

        let status = response.status();
        tracing::debug!(
            url = url,
            status = status.as_u16(),
            "Received Crawl4AI response"
        );

        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            tracing::warn!(
                url = url,
                status = status.as_u16(),
                response_body = %body,
                "Crawl4AI returned HTTP error"
            );
            return Ok(CrawledPage {
                url: url.to_string(),
                title: None,
                markdown: String::new(),
                description: None,
                crawled_at: chrono::Utc::now(),
                success: false,
                error: Some(format!(
                    "HTTP {}: {}",
                    status.as_u16(),
                    truncate_error(&body, 200)
                )),
            });
        }

        let body_text = response
            .text()
            .await
            .context("Failed to read response body")?;

        let result: Crawl4AIResponse = match serde_json::from_str(&body_text) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(
                    url = url,
                    error = %e,
                    body_preview = %truncate_error(&body_text, 500),
                    "Failed to parse Crawl4AI response"
                );
                return Ok(CrawledPage {
                    url: url.to_string(),
                    title: None,
                    markdown: String::new(),
                    description: None,
                    crawled_at: chrono::Utc::now(),
                    success: false,
                    error: Some(format!("parse error: {}", e)),
                });
            }
        };

        if let Some(page_result) = result.results.into_iter().next() {
            if page_result.success {
                let markdown_len = page_result.markdown.as_ref().map(|m| m.len()).unwrap_or(0);
                tracing::info!(
                    url = url,
                    markdown_length = markdown_len,
                    has_title = page_result
                        .metadata
                        .as_ref()
                        .and_then(|m| m.title.as_ref())
                        .is_some(),
                    "Successfully crawled page"
                );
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
                let error_msg = page_result
                    .error
                    .clone()
                    .unwrap_or_else(|| "Crawl reported failure".to_string());
                tracing::warn!(
                    url = url,
                    error = %error_msg,
                    "Crawl4AI reported crawl failure"
                );
                Ok(CrawledPage {
                    url: url.to_string(),
                    title: None,
                    markdown: String::new(),
                    description: None,
                    crawled_at: chrono::Utc::now(),
                    success: false,
                    error: Some(error_msg),
                })
            }
        } else {
            tracing::warn!(url = url, "Crawl4AI returned empty results array");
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
                    self.crawl_to_markdown(&url_clone)
                        .await
                        .unwrap_or_else(|e| CrawledPage {
                            url: url_clone,
                            title: None,
                            markdown: String::new(),
                            description: None,
                            crawled_at: chrono::Utc::now(),
                            success: false,
                            error: Some(e.to_string()),
                        })
                }
            })
            .buffer_unordered(max_concurrent)
            .collect()
            .await;

        results
    }

    /// Check if the Crawl4AI service is available with detailed diagnostics
    pub async fn health_check(&self) -> Result<bool> {
        let url = format!("{}/health", self.base_url);

        tracing::debug!(url = url, "Checking Crawl4AI health endpoint");

        match self.client.get(&url).send().await {
            Ok(response) => {
                let status = response.status();
                if status.is_success() {
                    tracing::info!(
                        base_url = %self.base_url,
                        "Crawl4AI health check passed"
                    );
                    Ok(true)
                } else {
                    let body = response.text().await.unwrap_or_default();
                    tracing::warn!(
                        base_url = %self.base_url,
                        status = status.as_u16(),
                        body = %truncate_error(&body, 200),
                        "Crawl4AI health check returned non-success status"
                    );
                    Ok(false)
                }
            }
            Err(e) => {
                tracing::warn!(
                    base_url = %self.base_url,
                    error = %e,
                    "Crawl4AI health check failed"
                );
                Ok(false)
            }
        }
    }

    /// Detailed health check with diagnostics information
    pub async fn health_check_detailed(&self) -> HealthCheckResult {
        let url = format!("{}/health", self.base_url);
        let start = std::time::Instant::now();

        match self.client.get(&url).send().await {
            Ok(response) => {
                let latency_ms = start.elapsed().as_millis() as u64;
                let status = response.status().as_u16();
                let body = response.text().await.unwrap_or_default();

                HealthCheckResult {
                    available: (200..300).contains(&status),
                    status_code: Some(status),
                    latency_ms: Some(latency_ms),
                    error: if (200..300).contains(&status) {
                        None
                    } else {
                        Some(format!("HTTP {}: {}", status, truncate_error(&body, 100)))
                    },
                    base_url: self.base_url.clone(),
                }
            }
            Err(e) => {
                let latency_ms = start.elapsed().as_millis() as u64;
                let error_kind = categorize_reqwest_error(&e);

                HealthCheckResult {
                    available: false,
                    status_code: None,
                    latency_ms: Some(latency_ms),
                    error: Some(format!("{}: {}", error_kind, e)),
                    base_url: self.base_url.clone(),
                }
            }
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

/// Result of a detailed health check
#[derive(Debug, Clone)]
pub struct HealthCheckResult {
    /// Whether the service is available and responding
    pub available: bool,
    /// HTTP status code (if response received)
    pub status_code: Option<u16>,
    /// Response latency in milliseconds
    pub latency_ms: Option<u64>,
    /// Error message if health check failed
    pub error: Option<String>,
    /// Base URL that was checked
    pub base_url: String,
}

impl std::fmt::Display for HealthCheckResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.available {
            write!(
                f,
                "✓ {} ({}ms)",
                self.base_url,
                self.latency_ms.unwrap_or(0)
            )
        } else {
            write!(
                f,
                "✗ {} - {}",
                self.base_url,
                self.error.as_deref().unwrap_or("unknown error")
            )
        }
    }
}

/// Categorize an error for logging and retry decisions
fn categorize_error(error: &anyhow::Error) -> CrawlErrorKind {
    categorize_error_str(&error.to_string())
}

/// Categorize error from a reqwest error
fn categorize_reqwest_error(error: &reqwest::Error) -> CrawlErrorKind {
    if error.is_timeout() {
        CrawlErrorKind::Timeout
    } else if error.is_connect() {
        CrawlErrorKind::Network
    } else if error.is_decode() {
        CrawlErrorKind::Parse
    } else if let Some(status) = error.status() {
        CrawlErrorKind::HttpError(status.as_u16())
    } else {
        categorize_error_str(&error.to_string())
    }
}

/// Categorize error from a string representation
fn categorize_error_str(error_str: &str) -> CrawlErrorKind {
    let error_lower = error_str.to_lowercase();

    if error_lower.contains("timeout") || error_lower.contains("timed out") {
        CrawlErrorKind::Timeout
    } else if error_lower.contains("connection")
        || error_lower.contains("dns")
        || error_lower.contains("network")
        || error_lower.contains("tcp")
    {
        CrawlErrorKind::Network
    } else if error_lower.contains("parse")
        || error_lower.contains("json")
        || error_lower.contains("deserialize")
    {
        CrawlErrorKind::Parse
    } else {
        CrawlErrorKind::CrawlFailed
    }
}

/// Truncate an error message for logging
fn truncate_error(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}...", &s[..max_len])
    }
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

    #[test]
    fn test_crawl4ai_client_with_custom_retries() {
        let client = Crawl4AIClient::with_retries("http://localhost:11235", 30, 5);
        assert!(client.is_ok());
        assert_eq!(client.unwrap().max_retries, 5);
    }

    #[test]
    fn test_crawl_error_kind_display() {
        assert_eq!(CrawlErrorKind::Network.to_string(), "network error");
        assert_eq!(CrawlErrorKind::HttpError(503).to_string(), "HTTP 503");
        assert_eq!(CrawlErrorKind::Timeout.to_string(), "timeout");
        assert_eq!(CrawlErrorKind::Parse.to_string(), "parse error");
        assert_eq!(CrawlErrorKind::CrawlFailed.to_string(), "crawl failed");
        assert_eq!(CrawlErrorKind::NoResults.to_string(), "no results");
    }

    #[test]
    fn test_crawl_error_kind_retryable() {
        assert!(CrawlErrorKind::Network.is_retryable());
        assert!(CrawlErrorKind::Timeout.is_retryable());
        assert!(CrawlErrorKind::HttpError(502).is_retryable());
        assert!(CrawlErrorKind::HttpError(503).is_retryable());
        assert!(CrawlErrorKind::HttpError(504).is_retryable());
        assert!(CrawlErrorKind::HttpError(429).is_retryable());

        assert!(!CrawlErrorKind::HttpError(404).is_retryable());
        assert!(!CrawlErrorKind::HttpError(400).is_retryable());
        assert!(!CrawlErrorKind::Parse.is_retryable());
        assert!(!CrawlErrorKind::CrawlFailed.is_retryable());
        assert!(!CrawlErrorKind::NoResults.is_retryable());
    }

    #[test]
    fn test_categorize_error_timeout() {
        let err = anyhow::anyhow!("request timed out after 30s");
        assert_eq!(categorize_error(&err), CrawlErrorKind::Timeout);

        let err = anyhow::anyhow!("operation timeout");
        assert_eq!(categorize_error(&err), CrawlErrorKind::Timeout);
    }

    #[test]
    fn test_categorize_error_network() {
        let err = anyhow::anyhow!("connection refused");
        assert_eq!(categorize_error(&err), CrawlErrorKind::Network);

        let err = anyhow::anyhow!("DNS resolution failed");
        assert_eq!(categorize_error(&err), CrawlErrorKind::Network);

        let err = anyhow::anyhow!("TCP connection error");
        assert_eq!(categorize_error(&err), CrawlErrorKind::Network);
    }

    #[test]
    fn test_categorize_error_parse() {
        let err = anyhow::anyhow!("failed to parse JSON");
        assert_eq!(categorize_error(&err), CrawlErrorKind::Parse);

        let err = anyhow::anyhow!("deserialize error");
        assert_eq!(categorize_error(&err), CrawlErrorKind::Parse);
    }

    #[test]
    fn test_categorize_error_default() {
        let err = anyhow::anyhow!("some unknown error");
        assert_eq!(categorize_error(&err), CrawlErrorKind::CrawlFailed);
    }

    #[test]
    fn test_truncate_error_short() {
        let short = "short error";
        assert_eq!(truncate_error(short, 50), "short error");
    }

    #[test]
    fn test_truncate_error_long() {
        let long = "this is a very long error message that should be truncated";
        let truncated = truncate_error(long, 20);
        assert_eq!(truncated, "this is a very long ...");
        assert!(truncated.len() <= 23);
    }

    #[test]
    fn test_health_check_result_display_available() {
        let result = HealthCheckResult {
            available: true,
            status_code: Some(200),
            latency_ms: Some(150),
            error: None,
            base_url: "http://localhost:11235".to_string(),
        };
        assert!(result.to_string().contains("✓"));
        assert!(result.to_string().contains("150ms"));
    }

    #[test]
    fn test_health_check_result_display_unavailable() {
        let result = HealthCheckResult {
            available: false,
            status_code: None,
            latency_ms: Some(50),
            error: Some("connection refused".to_string()),
            base_url: "http://localhost:11235".to_string(),
        };
        assert!(result.to_string().contains("✗"));
        assert!(result.to_string().contains("connection refused"));
    }
}
