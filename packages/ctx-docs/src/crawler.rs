//! Documentation crawler - fetch and convert documentation to markdown
//!
//! Handles both URL-based crawling (via Crawl4AI) and local file reading.

use anyhow::{Context, Result};
use chrono::Utc;
use futures::stream::{self, StreamExt};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;

use super::discovery::{DiscoveryResult, DocsDiscovery};
use super::models::{CrawlProgress, DocPage, DocsMetadata};
use ctx_core::config::DocsConfig;
use ctx_web::Crawl4AIClient;

/// Progress callback type
pub type ProgressCallback = Box<dyn Fn(&CrawlProgress) + Send + Sync>;

/// Documentation crawler service
pub struct DocsCrawler {
    config: DocsConfig,
    discovery: DocsDiscovery,
    crawl4ai: Option<Crawl4AIClient>,
}

impl DocsCrawler {
    pub fn new(config: DocsConfig, crawl4ai_url: &str, crawl_timeout: u64) -> Result<Self> {
        let discovery = DocsDiscovery::new(config.clone())?;
        let crawl4ai = Crawl4AIClient::new(crawl4ai_url, crawl_timeout).ok();

        Ok(Self {
            config,
            discovery,
            crawl4ai,
        })
    }

    /// Create a crawler for local files only (no Crawl4AI needed)
    pub fn new_local_only(config: DocsConfig) -> Result<Self> {
        let discovery = DocsDiscovery::new(config.clone())?;

        Ok(Self {
            config,
            discovery,
            crawl4ai: None,
        })
    }

    /// Crawl documentation from a URL with the discovery fallback chain
    pub async fn crawl_url(
        &self,
        url: &str,
        name: &str,
        max_concurrent: usize,
        on_progress: Option<ProgressCallback>,
    ) -> Result<Vec<DocPage>> {
        let crawl4ai = self
            .crawl4ai
            .as_ref()
            .context("Crawl4AI client not configured for URL crawling")?;

        // Discover URLs
        let discovery = self.discovery.discover_from_url(url).await?;

        // If discovery returned raw content (llms-full.txt), use it directly
        if let Some(raw_content) = discovery.raw_content {
            return Ok(vec![DocPage {
                source: url.to_string(),
                title: Some(name.to_string()),
                content: raw_content,
                headers: vec![],
                metadata: DocsMetadata {
                    library_name: Some(name.to_string()),
                    ..Default::default()
                },
                crawled_at: Utc::now(),
            }]);
        }

        // Apply max_pages limit
        let urls: Vec<String> = discovery
            .urls
            .into_iter()
            .take(self.config.max_pages)
            .collect();

        if urls.is_empty() {
            anyhow::bail!("No URLs discovered for crawling");
        }

        // Initialize progress tracking
        let progress = Arc::new(Mutex::new(CrawlProgress::new(urls.len())));

        // Report initial progress
        if let Some(ref callback) = on_progress {
            let p = progress.lock().await;
            callback(&p);
        }

        // Crawl URLs concurrently
        let pages: Vec<DocPage> = stream::iter(urls)
            .map(|url| {
                let crawl4ai = crawl4ai.clone();
                let name = name.to_string();
                let progress = Arc::clone(&progress);
                let on_progress = on_progress.as_ref();

                async move {
                    // Update current URL
                    {
                        let mut p = progress.lock().await;
                        p.current = Some(url.clone());
                    }

                    let result = Self::crawl_single_url(&crawl4ai, &url, &name).await;

                    // Update progress
                    {
                        let mut p = progress.lock().await;
                        match &result {
                            Ok(_) => p.record_success(),
                            Err(_) => p.record_failure(),
                        }

                        if let Some(callback) = on_progress {
                            callback(&p);
                        }
                    }

                    result
                }
            })
            .buffer_unordered(max_concurrent)
            .filter_map(|result| async move { result.ok() })
            .collect()
            .await;

        Ok(pages)
    }

    /// Crawl a single URL
    async fn crawl_single_url(
        crawl4ai: &Crawl4AIClient,
        url: &str,
        library_name: &str,
    ) -> Result<DocPage> {
        let crawled = crawl4ai.crawl_to_markdown(url).await?;

        if !crawled.success {
            anyhow::bail!(
                "Failed to crawl {}: {}",
                url,
                crawled.error.unwrap_or_default()
            );
        }

        // Extract headers from markdown content
        let headers = extract_headers(&crawled.markdown);

        Ok(DocPage {
            source: url.to_string(),
            title: crawled.title,
            content: crawled.markdown,
            headers,
            metadata: DocsMetadata {
                library_name: Some(library_name.to_string()),
                ..Default::default()
            },
            crawled_at: crawled.crawled_at,
        })
    }

    /// Crawl documentation from a local directory
    pub async fn crawl_local(
        &self,
        path: &Path,
        name: &str,
        on_progress: Option<ProgressCallback>,
    ) -> Result<Vec<DocPage>> {
        let discovery = self.discovery.discover_local(path)?;

        if discovery.urls.is_empty() {
            anyhow::bail!("No documentation files found in {}", path.display());
        }

        let progress = Arc::new(Mutex::new(CrawlProgress::new(discovery.urls.len())));

        if let Some(ref callback) = on_progress {
            let p = progress.lock().await;
            callback(&p);
        }

        let mut pages = Vec::new();

        for file_path in discovery.urls {
            {
                let mut p = progress.lock().await;
                p.current = Some(file_path.clone());
            }

            match self.read_local_file(&file_path, name).await {
                Ok(page) => {
                    let mut p = progress.lock().await;
                    p.record_success();
                    pages.push(page);
                }
                Err(e) => {
                    let mut p = progress.lock().await;
                    p.record_failure();
                    tracing::warn!("Failed to read {}: {}", file_path, e);
                }
            }

            if let Some(ref callback) = on_progress {
                let p = progress.lock().await;
                callback(&p);
            }
        }

        Ok(pages)
    }

    /// Read and process a local documentation file
    async fn read_local_file(&self, file_path: &str, library_name: &str) -> Result<DocPage> {
        let path = Path::new(file_path);
        let content = tokio::fs::read_to_string(path)
            .await
            .with_context(|| format!("Failed to read file: {}", file_path))?;

        // Convert to markdown if needed (HTML files)
        let markdown = if file_path.ends_with(".html") || file_path.ends_with(".htm") {
            convert_html_to_markdown(&content)
        } else {
            content
        };

        let headers = extract_headers(&markdown);
        let title = headers.first().cloned();

        Ok(DocPage {
            source: file_path.to_string(),
            title,
            content: markdown,
            headers,
            metadata: DocsMetadata {
                library_name: Some(library_name.to_string()),
                ..Default::default()
            },
            crawled_at: Utc::now(),
        })
    }

    /// Determine if input is a URL or local path
    pub fn is_url(input: &str) -> bool {
        input.starts_with("http://") || input.starts_with("https://")
    }

    /// Get the discovery result for a URL (for inspection)
    pub async fn discover(&self, url: &str) -> Result<DiscoveryResult> {
        self.discovery.discover_from_url(url).await
    }
}

/// Extract markdown headers from content
fn extract_headers(content: &str) -> Vec<String> {
    let mut headers = Vec::new();

    for line in content.lines() {
        let trimmed = line.trim();

        // Match markdown headers (# Header)
        if trimmed.starts_with('#') {
            let header = trimmed.trim_start_matches('#').trim();
            if !header.is_empty() {
                headers.push(header.to_string());
            }
        }
    }

    headers
}

/// Basic HTML to markdown conversion
fn convert_html_to_markdown(html: &str) -> String {
    // This is a simple implementation - could be enhanced with html2md crate
    let mut result = html.to_string();

    // Remove script and style tags with content
    let script_re = regex::Regex::new(r"(?s)<script[^>]*>.*?</script>").unwrap();
    result = script_re.replace_all(&result, "").to_string();

    let style_re = regex::Regex::new(r"(?s)<style[^>]*>.*?</style>").unwrap();
    result = style_re.replace_all(&result, "").to_string();

    // Convert common HTML tags
    let replacements = [
        (r"<h1[^>]*>([^<]*)</h1>", "# $1\n"),
        (r"<h2[^>]*>([^<]*)</h2>", "## $1\n"),
        (r"<h3[^>]*>([^<]*)</h3>", "### $1\n"),
        (r"<h4[^>]*>([^<]*)</h4>", "#### $1\n"),
        (r"<h5[^>]*>([^<]*)</h5>", "##### $1\n"),
        (r"<h6[^>]*>([^<]*)</h6>", "###### $1\n"),
        (r"<p[^>]*>", "\n"),
        (r"</p>", "\n"),
        (r"<br\s*/?>", "\n"),
        (r"<strong[^>]*>([^<]*)</strong>", "**$1**"),
        (r"<b[^>]*>([^<]*)</b>", "**$1**"),
        (r"<em[^>]*>([^<]*)</em>", "*$1*"),
        (r"<i[^>]*>([^<]*)</i>", "*$1*"),
        (r"<code[^>]*>([^<]*)</code>", "`$1`"),
        (r"<li[^>]*>", "- "),
        (r"</li>", "\n"),
    ];

    for (pattern, replacement) in replacements {
        if let Ok(re) = regex::Regex::new(pattern) {
            result = re.replace_all(&result, replacement).to_string();
        }
    }

    // Remove remaining HTML tags
    let tag_re = regex::Regex::new(r"<[^>]+>").unwrap();
    result = tag_re.replace_all(&result, "").to_string();

    // Decode common HTML entities
    result = result
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");

    // Normalize whitespace
    let whitespace_re = regex::Regex::new(r"\n{3,}").unwrap();
    result = whitespace_re.replace_all(&result, "\n\n").to_string();

    result.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_url() {
        assert!(DocsCrawler::is_url("https://docs.example.com"));
        assert!(DocsCrawler::is_url("http://localhost:8080"));
        assert!(!DocsCrawler::is_url("/path/to/docs"));
        assert!(!DocsCrawler::is_url("./docs"));
    }

    #[test]
    fn test_extract_headers() {
        let content = r#"
# Main Title

Some content here.

## Section One

More content.

### Subsection

Even more content.

## Section Two
"#;

        let headers = extract_headers(content);
        assert_eq!(headers.len(), 4);
        assert_eq!(headers[0], "Main Title");
        assert_eq!(headers[1], "Section One");
        assert_eq!(headers[2], "Subsection");
        assert_eq!(headers[3], "Section Two");
    }

    #[test]
    fn test_html_to_markdown() {
        let html = r#"
<h1>Title</h1>
<p>A <strong>bold</strong> statement with <em>emphasis</em>.</p>
<code>inline code</code>
"#;

        let md = convert_html_to_markdown(html);
        assert!(md.contains("# Title"));
        assert!(md.contains("**bold**"));
        assert!(md.contains("*emphasis*"));
        assert!(md.contains("`inline code`"));
    }
}
