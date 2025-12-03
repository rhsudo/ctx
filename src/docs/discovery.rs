//! Documentation discovery - find documentation URLs or files
//!
//! Supports multiple discovery methods:
//! - llms-full.txt / llms.txt for LLM-optimized documentation
//! - sitemap.xml for standard site discovery
//! - Local file discovery for directory paths

use anyhow::{Context, Result};
use ignore::WalkBuilder;
use reqwest::Client;
use std::path::Path;
use std::time::Duration;

use crate::config::DocsConfig;
use super::models::{LlmsTxtEntry, SitemapEntry};

/// Source of discovered documentation URLs
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoverySource {
    /// Found via llms-full.txt
    LlmsFullTxt,
    /// Found via llms.txt
    LlmsTxt,
    /// Found via sitemap.xml
    Sitemap,
    /// Direct URL (no discovery)
    Direct,
    /// Local file path
    LocalFile,
}

/// Result of documentation discovery
#[derive(Debug, Clone)]
pub struct DiscoveryResult {
    /// Source of the discovery
    pub source: DiscoverySource,

    /// Discovered URLs or file paths
    pub urls: Vec<String>,

    /// Raw content if available (for llms.txt with inline content)
    pub raw_content: Option<String>,
}

/// Documentation discovery service
pub struct DocsDiscovery {
    config: DocsConfig,
    client: Client,
}

impl DocsDiscovery {
    pub fn new(config: DocsConfig) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .build()?;

        Ok(Self { config, client })
    }

    /// Discover documentation URLs from a base URL
    /// Follows fallback chain: llms-full.txt -> llms.txt -> sitemap.xml -> direct
    pub async fn discover_from_url(&self, base_url: &str) -> Result<DiscoveryResult> {
        let base = base_url.trim_end_matches('/');

        // Try llms-full.txt first - always treated as raw content (complete docs)
        if let Ok(content) = self.fetch_text_file(base, "llms-full.txt").await {
            tracing::info!("Found llms-full.txt, using as raw content");
            return Ok(DiscoveryResult {
                source: DiscoverySource::LlmsFullTxt,
                urls: vec![],
                raw_content: Some(content),
            });
        }

        // Try llms.txt - can be either URL list or raw content
        if let Ok(result) = self.try_llms_txt(base, "llms.txt").await {
            if !result.urls.is_empty() || result.raw_content.is_some() {
                tracing::info!("Discovered {} URLs from llms.txt", result.urls.len());
                return Ok(DiscoveryResult {
                    source: DiscoverySource::LlmsTxt,
                    ..result
                });
            }
        }

        // Try sitemap.xml
        if let Ok(result) = self.try_sitemap(base).await {
            if !result.urls.is_empty() {
                tracing::info!("Discovered {} URLs from sitemap.xml", result.urls.len());
                return Ok(result);
            }
        }

        // Fall back to direct URL
        tracing::info!("No discovery files found, using direct URL");
        Ok(DiscoveryResult {
            source: DiscoverySource::Direct,
            urls: vec![base_url.to_string()],
            raw_content: None,
        })
    }

    /// Fetch a text file from URL
    async fn fetch_text_file(&self, base_url: &str, filename: &str) -> Result<String> {
        let url = format!("{}/{}", base_url, filename);
        tracing::debug!("Trying to fetch: {}", url);

        let response = self
            .client
            .get(&url)
            .send()
            .await
            .context("Failed to fetch file")?;

        if !response.status().is_success() {
            anyhow::bail!("{} not found (status: {})", filename, response.status());
        }

        response
            .text()
            .await
            .context("Failed to read file content")
    }

    /// Try to fetch and parse llms.txt (URL list format)
    async fn try_llms_txt(&self, base_url: &str, filename: &str) -> Result<DiscoveryResult> {
        let content = self.fetch_text_file(base_url, filename).await?;

        let entries = parse_llms_txt(&content);

        if entries.is_empty() {
            // The file exists but contains no links - might be raw content
            Ok(DiscoveryResult {
                source: DiscoverySource::LlmsTxt,
                urls: vec![],
                raw_content: Some(content),
            })
        } else {
            let urls = entries.into_iter().map(|e| e.url).collect();
            Ok(DiscoveryResult {
                source: DiscoverySource::LlmsTxt,
                urls,
                raw_content: None,
            })
        }
    }

    /// Try to fetch and parse sitemap.xml
    async fn try_sitemap(&self, base_url: &str) -> Result<DiscoveryResult> {
        let url = format!("{}/sitemap.xml", base_url);
        tracing::debug!("Trying to fetch: {}", url);

        let response = self
            .client
            .get(&url)
            .send()
            .await
            .context("Failed to fetch sitemap.xml")?;

        if !response.status().is_success() {
            anyhow::bail!("sitemap.xml not found (status: {})", response.status());
        }

        let content = response
            .text()
            .await
            .context("Failed to read sitemap.xml content")?;

        let entries = parse_sitemap_xml(&content)?;

        // Filter URLs based on include/exclude patterns
        let filtered_urls = self.filter_urls(entries);

        Ok(DiscoveryResult {
            source: DiscoverySource::Sitemap,
            urls: filtered_urls,
            raw_content: None,
        })
    }

    /// Filter sitemap URLs based on include/exclude patterns
    fn filter_urls(&self, entries: Vec<SitemapEntry>) -> Vec<String> {
        entries
            .into_iter()
            .filter(|entry| {
                let url = &entry.loc;

                // If include patterns are specified, URL must match at least one
                let passes_include = self.config.include_paths.is_empty()
                    || self.config.include_paths.iter().any(|p| url.contains(p));

                // URL must not match any exclude pattern
                let passes_exclude = !self.config.exclude_paths.iter().any(|p| url.contains(p));

                passes_include && passes_exclude
            })
            .map(|e| e.loc)
            .collect()
    }

    /// Discover local documentation files in a directory
    pub fn discover_local(&self, root: &Path) -> Result<DiscoveryResult> {
        let mut files = Vec::new();

        let walker = WalkBuilder::new(root)
            .hidden(false)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .build();

        for entry in walker {
            let entry = entry?;
            let path = entry.path();

            if path.is_dir() {
                continue;
            }

            if self.matches_doc_patterns(path) {
                files.push(path.to_string_lossy().to_string());
            }
        }

        tracing::info!("Discovered {} local documentation files", files.len());

        Ok(DiscoveryResult {
            source: DiscoverySource::LocalFile,
            urls: files,
            raw_content: None,
        })
    }

    /// Check if a file matches documentation patterns
    fn matches_doc_patterns(&self, path: &Path) -> bool {
        let file_name = match path.file_name() {
            Some(name) => name.to_string_lossy(),
            None => return false,
        };

        for pattern in &self.config.file_patterns {
            if pattern.starts_with("*.") {
                let ext = &pattern[1..];
                if file_name.ends_with(ext) {
                    return true;
                }
            }
        }

        false
    }
}

/// Parse llms.txt content into entries
/// Format: Lines containing URLs, optionally with descriptions
pub fn parse_llms_txt(content: &str) -> Vec<LlmsTxtEntry> {
    let mut entries = Vec::new();

    for line in content.lines() {
        let line = line.trim();

        // Skip empty lines and comments
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        // Try to extract URL from the line
        if let Some(url) = extract_url(line) {
            entries.push(LlmsTxtEntry {
                url: url.to_string(),
            });
        }
    }

    entries
}

/// Extract URL from a line of text
fn extract_url(text: &str) -> Option<&str> {
    // Find http:// or https:// URLs
    let start = text.find("http://").or_else(|| text.find("https://"))?;

    // Find the end of the URL (whitespace or end of string)
    let url_part = &text[start..];
    let end = url_part
        .find(|c: char| c.is_whitespace())
        .unwrap_or(url_part.len());

    let url = &url_part[..end];

    // Strip trailing punctuation commonly found in markdown/text (e.g., from "[text](url)")
    let url = url.trim_end_matches([')', ']', ',', '.', ';', ':', '>', '"', '\'']);

    if url.is_empty() {
        None
    } else {
        Some(url)
    }
}

/// Parse sitemap.xml content into entries
pub fn parse_sitemap_xml(content: &str) -> Result<Vec<SitemapEntry>> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_str(content);
    reader.config_mut().trim_text(true);

    let mut entries = Vec::new();
    let mut current_entry: Option<SitemapEntry> = None;
    let mut current_tag = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let tag_name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                current_tag = tag_name.clone();

                if tag_name == "url" {
                    current_entry = Some(SitemapEntry {
                        loc: String::new(),
                        lastmod: None,
                        changefreq: None,
                        priority: None,
                    });
                }
            }
            Ok(Event::Text(e)) => {
                if let Some(ref mut entry) = current_entry {
                    let text = e.unescape().unwrap_or_default().to_string();
                    match current_tag.as_str() {
                        "loc" => entry.loc = text,
                        "lastmod" => entry.lastmod = Some(text),
                        "changefreq" => entry.changefreq = Some(text),
                        "priority" => entry.priority = text.parse().ok(),
                        _ => {}
                    }
                }
            }
            Ok(Event::End(e)) => {
                let tag_name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if tag_name == "url" {
                    if let Some(entry) = current_entry.take() {
                        if !entry.loc.is_empty() {
                            entries.push(entry);
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                tracing::warn!("Error parsing sitemap.xml: {}", e);
                break;
            }
            _ => {}
        }
    }

    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_llms_txt_simple() {
        let content = r#"
# Documentation links
https://docs.example.com/guide Getting Started Guide
https://docs.example.com/api API Reference
"#;

        let entries = parse_llms_txt(content);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].url, "https://docs.example.com/guide");
        assert_eq!(entries[1].url, "https://docs.example.com/api");
    }

    #[test]
    fn test_parse_llms_txt_urls_only() {
        let content = r#"
https://example.com/docs/intro
https://example.com/docs/install
"#;

        let entries = parse_llms_txt(content);
        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn test_parse_sitemap_xml() {
        let content = r#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <url>
    <loc>https://example.com/docs/intro</loc>
    <lastmod>2024-01-01</lastmod>
  </url>
  <url>
    <loc>https://example.com/docs/api</loc>
    <priority>0.8</priority>
  </url>
</urlset>"#;

        let entries = parse_sitemap_xml(content).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].loc, "https://example.com/docs/intro");
        assert_eq!(entries[0].lastmod, Some("2024-01-01".to_string()));
        assert_eq!(entries[1].loc, "https://example.com/docs/api");
        assert_eq!(entries[1].priority, Some(0.8));
    }

    #[test]
    fn test_extract_url() {
        assert_eq!(
            extract_url("https://example.com/docs"),
            Some("https://example.com/docs")
        );
        assert_eq!(
            extract_url("Check out https://example.com/docs for more"),
            Some("https://example.com/docs")
        );
        assert_eq!(extract_url("no url here"), None);
    }

    #[test]
    fn test_extract_url_strips_trailing_punctuation() {
        // Markdown link syntax: [text](url)
        assert_eq!(
            extract_url("- [Agent Protocol](https://example.com/protocol)"),
            Some("https://example.com/protocol")
        );
        // URL with fragment and trailing paren
        assert_eq!(
            extract_url("https://example.com/docs#section)"),
            Some("https://example.com/docs#section")
        );
        // Multiple trailing chars
        assert_eq!(
            extract_url("https://example.com/path),"),
            Some("https://example.com/path")
        );
        // Trailing bracket
        assert_eq!(
            extract_url("[https://example.com/docs]"),
            Some("https://example.com/docs")
        );
        // Quote endings
        assert_eq!(
            extract_url("\"https://example.com/api\""),
            Some("https://example.com/api")
        );
    }
}
