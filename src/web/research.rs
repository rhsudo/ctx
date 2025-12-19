//! Research engine for comprehensive web investigations
//!
//! Provides multi-query agentic research with:
//! - LLM-generated search strategies
//! - Iterative coverage evaluation
//! - Comprehensive report generation

use anyhow::{Context, Result};
use async_openai::{
    config::OpenAIConfig,
    types::{
        ChatCompletionRequestMessage, ChatCompletionRequestSystemMessageArgs,
        ChatCompletionRequestUserMessageArgs, CreateChatCompletionRequestArgs,
    },
    Client,
};
use futures::StreamExt;
use std::collections::HashSet;
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use crate::config::Config;
use crate::search::rerank::{RerankRequest, RerankService};
use crate::search::SearchEngine;

use super::client::{Crawl4AIClient, SearXNGClient};
use super::models::{
    CodeReference, CrawledPage, ResearchReport, ResearchSection, WebSearchResult, WebSession,
    WebSessionConfig, WebSource,
};
use super::session::{SessionManager, TaskItem};

const QUERY_GENERATION_PROMPT: &str = r#"You are a research assistant helping to investigate a topic comprehensively.

Given a research topic, generate 5-10 diverse search queries that would help gather comprehensive information. The queries should:
- Cover different aspects of the topic
- Include both broad and specific queries
- Consider different phrasings and synonyms
- Target practical implementation details when relevant

Output each query on a new line, prefixed with "- "."#;

const COVERAGE_EVALUATION_PROMPT: &str = r#"You are evaluating research coverage for a topic.

Given the research topic and the information gathered so far, determine:
1. What aspects are well covered (0.0-1.0 coverage score)
2. What gaps remain in the research
3. Suggested follow-up queries to fill gaps

Output in this format:
COVERAGE_SCORE: <score between 0.0 and 1.0>
GAPS:
- <gap 1>
- <gap 2>
FOLLOW_UP_QUERIES:
- <query 1>
- <query 2>"#;

const REPORT_GENERATION_PROMPT: &str = r#"You are a technical writer creating a comprehensive research report.

Based on the gathered information, create a well-structured report that:
- Starts with an executive summary
- Organizes findings into logical sections
- Includes practical examples and code snippets where relevant
- Cites sources using [Source N] format
- Notes any conflicting information or gaps

Format the report in Markdown."#;

const TERSE_REPORT_GENERATION_PROMPT: &str = r#"You are a technical writer creating a concise research summary.

Provide a brief, focused summary that:
- Leads with the most important finding
- Covers only key facts and actionable insights
- Omits unnecessary details and caveats
- Uses bullet points for clarity
- Keeps the entire response under 300 words
- Cites only the most relevant sources

Be direct and skip lengthy introductions."#;

/// Engine for comprehensive research investigations
pub struct ResearchEngine {
    searxng: SearXNGClient,
    crawl4ai: Crawl4AIClient,
    search_engine: Option<Arc<SearchEngine>>,
    client: Client<OpenAIConfig>,
    config: Config,
    rerank_service: Option<RerankService>,
}

impl ResearchEngine {
    /// Create a new research engine
    pub fn new(config: Config) -> Result<Self> {
        let chat_config = config
            .chat
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Chat configuration required for research"))?;

        let searxng = SearXNGClient::new(&config.web.searxng_url)?;
        let crawl4ai =
            Crawl4AIClient::new(&config.web.crawl4ai_url, config.web.crawl_timeout_secs)?;

        let mut openai_config = OpenAIConfig::default();
        if let Some(ref api_base) = chat_config.api_base {
            openai_config = openai_config.with_api_base(api_base);
        }
        if let Some(ref api_key) = chat_config.api_key {
            openai_config = openai_config.with_api_key(api_key);
        }

        let http_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(300))
            .build()?;

        let client = Client::with_config(openai_config).with_http_client(http_client);

        // Initialize rerank service if enabled
        let rerank_service = if config.embedding.rerank.enabled && config.query.rerank.web_research
        {
            match RerankService::from_config(
                config.embedding.rerank.clone(),
                config.embedding.api_base.as_deref(),
            ) {
                Ok(service) => {
                    tracing::info!("Reranking service initialized for web research");
                    Some(service)
                }
                Err(e) => {
                    tracing::warn!("Failed to initialize reranking service: {}", e);
                    None
                }
            }
        } else {
            None
        };

        Ok(Self {
            searxng,
            crawl4ai,
            search_engine: None,
            client,
            config,
            rerank_service,
        })
    }

    /// Create with an existing search engine for code index access
    pub fn with_search_engine(config: Config, search_engine: Arc<SearchEngine>) -> Result<Self> {
        let mut engine = Self::new(config)?;
        engine.search_engine = Some(search_engine);
        Ok(engine)
    }

    /// Conduct comprehensive research on a topic with additional options
    pub async fn research_with_options(
        &self,
        topic: &str,
        include_code_index: bool,
        index_name: Option<&str>,
        manager: &SessionManager,
        stream: bool,
        terse: bool,
    ) -> Result<ResearchReport> {
        self.research_internal(
            topic,
            include_code_index,
            index_name,
            manager,
            stream,
            terse,
        )
        .await
    }

    /// Conduct comprehensive research on a topic
    pub async fn research(
        &self,
        topic: &str,
        include_code_index: bool,
        index_name: Option<&str>,
        manager: &SessionManager,
        stream: bool,
    ) -> Result<ResearchReport> {
        self.research_internal(
            topic,
            include_code_index,
            index_name,
            manager,
            stream,
            false,
        )
        .await
    }

    /// Internal research implementation with terse mode support
    async fn research_internal(
        &self,
        topic: &str,
        include_code_index: bool,
        index_name: Option<&str>,
        manager: &SessionManager,
        stream: bool,
        terse: bool,
    ) -> Result<ResearchReport> {
        let session_config = WebSessionConfig {
            max_results_per_query: self.config.web.max_results_per_query,
            max_concurrent_crawls: self.config.web.max_concurrent_crawls,
            crawl_timeout_secs: self.config.web.crawl_timeout_secs,
            relevance_threshold: self.config.web.relevance_threshold,
            categories: self.config.web.search.default_categories.clone(),
            persist: false,
        };

        let mut session = WebSession::new(topic, session_config);
        let mut all_pages: Vec<CrawledPage> = Vec::new();
        let mut crawled_urls: HashSet<String> = HashSet::new();
        let mut all_queries: Vec<String> = Vec::new();

        // Phase 1: Generate initial search strategy
        manager.add_task(TaskItem::new("strategy", "Generating search strategy"));
        manager.start_task("strategy");
        let initial_queries = self.generate_search_queries(topic).await?;
        manager.complete_task("strategy");

        tracing::info!("Generated {} initial queries", initial_queries.len());

        // Phase 2: Execute searches iteratively
        let max_iterations = self.config.web.research.max_iterations;
        let coverage_threshold = self.config.web.research.coverage_threshold;
        let mut current_queries = initial_queries;
        let mut iteration = 0;

        while iteration < max_iterations {
            iteration += 1;
            let iter_id = format!("iter_{}", iteration);

            manager.add_task(TaskItem::new(
                &format!("{}_search", iter_id),
                &format!("Iteration {}: Searching", iteration),
            ));
            manager.start_task(&format!("{}_search", iter_id));

            // Execute searches for current queries
            let mut iteration_results: Vec<WebSearchResult> = Vec::new();
            for query in &current_queries {
                if all_queries.len() >= self.config.web.research.max_queries {
                    break;
                }

                let results = self
                    .searxng
                    .search(
                        query,
                        &session.config.categories,
                        session.config.max_results_per_query,
                    )
                    .await?;

                iteration_results.extend(results);
                session.add_query(query);
                all_queries.push(query.clone());
            }

            manager.complete_task(&format!("{}_search", iter_id));

            // Deduplicate URLs
            let new_urls: Vec<String> = iteration_results
                .iter()
                .filter(|r| r.score >= session.config.relevance_threshold)
                .filter(|r| !crawled_urls.contains(&r.url))
                .map(|r| r.url.clone())
                .collect();

            if new_urls.is_empty() {
                tracing::info!("No new URLs to crawl in iteration {}", iteration);
                break;
            }

            // Crawl new URLs
            manager.add_task(TaskItem::new(
                &format!("{}_crawl", iter_id),
                &format!("Iteration {}: Crawling {} URLs", iteration, new_urls.len()),
            ));
            manager.start_task(&format!("{}_crawl", iter_id));

            let pages = self
                .crawl4ai
                .crawl_batch(&new_urls, session.config.max_concurrent_crawls)
                .await;

            for page in pages {
                if page.success {
                    crawled_urls.insert(page.url.clone());
                    session.add_crawled_url(&page.url);
                    all_pages.push(page);
                }
            }

            manager.complete_task(&format!("{}_crawl", iter_id));

            // Rerank pages to keep only the most relevant
            if self.rerank_service.is_some() {
                manager.add_task(TaskItem::new(
                    &format!("{}_rerank", iter_id),
                    &format!("Iteration {}: Reranking pages", iteration),
                ));
                manager.start_task(&format!("{}_rerank", iter_id));

                // Determine how many pages to keep (configurable via rerank top_k)
                // Keep more pages than top_k to allow for iterative refinement
                // But cap total pages to avoid memory issues
                let rerank_limit = (self.config.embedding.rerank.top_k * 5).min(100);

                match self
                    .rerank_crawled_pages(topic, all_pages.clone(), rerank_limit)
                    .await
                {
                    Ok(reranked) => {
                        all_pages = reranked;
                        tracing::info!(
                            "After reranking, keeping {} most relevant pages",
                            all_pages.len()
                        );
                    }
                    Err(e) => {
                        tracing::warn!("Reranking failed, keeping all pages: {}", e);
                    }
                }

                manager.complete_task(&format!("{}_rerank", iter_id));
            }

            // Evaluate coverage and generate follow-up queries
            if iteration < max_iterations {
                manager.add_task(TaskItem::new(
                    &format!("{}_eval", iter_id),
                    &format!("Iteration {}: Evaluating coverage", iteration),
                ));
                manager.start_task(&format!("{}_eval", iter_id));

                let (coverage, follow_ups) = self.evaluate_coverage(topic, &all_pages).await?;
                manager.complete_task(&format!("{}_eval", iter_id));

                tracing::info!(
                    "Coverage after iteration {}: {:.1}%",
                    iteration,
                    coverage * 100.0
                );

                if coverage >= coverage_threshold {
                    tracing::info!("Coverage threshold reached, stopping iteration");
                    break;
                }

                current_queries = follow_ups;
                if current_queries.is_empty() {
                    break;
                }
            }
        }

        // Phase 3: Get code references if requested
        let code_references = if include_code_index {
            manager.add_task(TaskItem::new("code", "Searching code index"));
            manager.start_task("code");

            let refs = if let (Some(search_engine), Some(name)) = (&self.search_engine, index_name)
            {
                let results = search_engine.search(name, topic, 10).await?;
                results
                    .into_iter()
                    .map(|r| CodeReference {
                        file_path: r.file_path,
                        start_line: r.start_line,
                        end_line: r.end_line,
                        content: r.content,
                    })
                    .collect()
            } else {
                vec![]
            };

            manager.complete_task("code");
            refs
        } else {
            vec![]
        };

        // Phase 4: Generate report
        manager.add_task(TaskItem::new("report", "Generating research report"));
        manager.start_task("report");

        let report = self
            .generate_report(topic, &all_pages, &code_references, &session, stream, terse)
            .await?;

        manager.complete_task("report");

        Ok(report)
    }

    /// Generate search queries for a topic
    async fn generate_search_queries(&self, topic: &str) -> Result<Vec<String>> {
        let chat_config = self.config.chat.as_ref().unwrap();

        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(QUERY_GENERATION_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(format!("Research topic: {}", topic))
                .build()?
                .into(),
        ];

        let request = CreateChatCompletionRequestArgs::default()
            .model(&chat_config.model)
            .messages(messages)
            .max_tokens(500u32)
            .build()?;

        let response = self
            .client
            .chat()
            .create(request)
            .await
            .context("Failed to generate search queries")?;

        let content = response
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .unwrap_or_default();

        let queries: Vec<String> = content
            .lines()
            .filter_map(|line| {
                let trimmed = line.trim();
                if trimmed.starts_with("- ")
                    || trimmed.starts_with("* ")
                    || trimmed.starts_with("1.")
                    || trimmed.starts_with("2.")
                    || trimmed.starts_with("3.")
                {
                    Some(trimmed[2..].trim().to_string())
                } else if !trimmed.is_empty() && !trimmed.starts_with('#') {
                    Some(trimmed.to_string())
                } else {
                    None
                }
            })
            .filter(|q| !q.is_empty())
            .take(10)
            .collect();

        Ok(queries)
    }

    /// Evaluate research coverage and generate follow-up queries
    async fn evaluate_coverage(
        &self,
        topic: &str,
        pages: &[CrawledPage],
    ) -> Result<(f64, Vec<String>)> {
        let chat_config = self.config.chat.as_ref().unwrap();

        // Summarize gathered information
        let summary: String = pages
            .iter()
            .take(10)
            .map(|p| {
                format!(
                    "- {}: {}",
                    p.title.as_deref().unwrap_or("Untitled"),
                    p.markdown.chars().take(200).collect::<String>()
                )
            })
            .collect::<Vec<_>>()
            .join("\n");

        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(COVERAGE_EVALUATION_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(format!(
                    "Research topic: {}\n\nInformation gathered:\n{}",
                    topic, summary
                ))
                .build()?
                .into(),
        ];

        let request = CreateChatCompletionRequestArgs::default()
            .model(&chat_config.model)
            .messages(messages)
            .max_tokens(500u32)
            .build()?;

        let response = self
            .client
            .chat()
            .create(request)
            .await
            .context("Failed to evaluate coverage")?;

        let content = response
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .unwrap_or_default();

        // Parse coverage score
        let coverage = content
            .lines()
            .find(|l| l.starts_with("COVERAGE_SCORE:"))
            .and_then(|l| l.split(':').nth(1))
            .and_then(|s| s.trim().parse::<f64>().ok())
            .unwrap_or(0.5);

        // Parse follow-up queries
        let mut in_queries = false;
        let follow_ups: Vec<String> = content
            .lines()
            .filter_map(|line| {
                if line.starts_with("FOLLOW_UP_QUERIES:") {
                    in_queries = true;
                    return None;
                }
                if line.starts_with("GAPS:") {
                    in_queries = false;
                    return None;
                }
                if in_queries && line.trim().starts_with("- ") {
                    Some(line.trim()[2..].to_string())
                } else {
                    None
                }
            })
            .take(5)
            .collect();

        Ok((coverage, follow_ups))
    }

    /// Generate the final research report
    async fn generate_report(
        &self,
        topic: &str,
        pages: &[CrawledPage],
        code_refs: &[CodeReference],
        session: &WebSession,
        stream: bool,
        terse: bool,
    ) -> Result<ResearchReport> {
        let chat_config = self.config.chat.as_ref().unwrap();

        // Build context from pages
        let mut context = String::new();
        for (i, page) in pages.iter().take(15).enumerate() {
            context.push_str(&format!(
                "## Source {} - {}\nURL: {}\n\n{}\n\n---\n\n",
                i + 1,
                page.title.as_deref().unwrap_or("Untitled"),
                page.url,
                truncate_content(&page.markdown, 1500)
            ));
        }

        // Add code references
        if !code_refs.is_empty() {
            context.push_str("\n## Code References from Local Index\n\n");
            for (i, code) in code_refs.iter().take(5).enumerate() {
                context.push_str(&format!(
                    "### Code {} - {} (lines {}-{})\n```\n{}\n```\n\n",
                    i + 1,
                    code.file_path,
                    code.start_line,
                    code.end_line,
                    code.content
                ));
            }
        }

        // Use terse prompt when requested
        let prompt = if terse {
            TERSE_REPORT_GENERATION_PROMPT
        } else {
            REPORT_GENERATION_PROMPT
        };

        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(prompt)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(format!(
                    "Research topic: {}\n\n## Sources\n\n{}",
                    topic, context
                ))
                .build()?
                .into(),
        ];

        let report_content = if stream {
            let request = CreateChatCompletionRequestArgs::default()
                .model(&chat_config.model)
                .messages(messages)
                .stream(true)
                .build()?;

            let mut response_stream = self
                .client
                .chat()
                .create_stream(request)
                .await
                .context("Failed to create streaming report")?;

            let mut full_content = String::new();
            let mut stdout = std::io::stdout();

            while let Some(result) = response_stream.next().await {
                match result {
                    Ok(response) => {
                        for choice in response.choices {
                            if let Some(content) = choice.delta.content {
                                full_content.push_str(&content);
                                let _ = stdout.write_all(content.as_bytes());
                                let _ = stdout.flush();
                            }
                        }
                    }
                    Err(e) => {
                        tracing::warn!("Stream error: {}", e);
                        break;
                    }
                }
            }

            // Add newline after streaming completes
            let _ = stdout.write_all(b"\n");
            let _ = stdout.flush();

            if full_content.is_empty() {
                "Unable to generate report.".to_string()
            } else {
                full_content
            }
        } else {
            let request = CreateChatCompletionRequestArgs::default()
                .model(&chat_config.model)
                .messages(messages)
                .build()?;

            let response = self
                .client
                .chat()
                .create(request)
                .await
                .context("Failed to generate report")?;

            response
                .choices
                .into_iter()
                .next()
                .and_then(|c| c.message.content)
                .unwrap_or_else(|| "Unable to generate report.".to_string())
        };

        // Parse report into sections
        let (summary, sections) = parse_report(&report_content);

        // Build sources list
        let sources: Vec<WebSource> = pages
            .iter()
            .map(|p| WebSource {
                url: p.url.clone(),
                title: p.title.clone().unwrap_or_else(|| "Untitled".to_string()),
                excerpt: p.markdown.chars().take(200).collect(),
            })
            .collect();

        Ok(ResearchReport {
            topic: topic.to_string(),
            summary,
            sections,
            sources,
            code_references: code_refs.to_vec(),
            queries: session.queries.clone(),
            coverage_score: 0.8, // TODO: calculate actual coverage
            session_id: session.id.clone(),
            generated_at: chrono::Utc::now(),
        })
    }

    /// Create a session manager
    pub fn create_session_manager(&self) -> SessionManager {
        SessionManager::new()
    }

    /// Rerank crawled pages based on relevance to the research topic
    ///
    /// This filters and ranks pages to surface the most relevant content for the research topic.
    /// Pages are scored based on their semantic relevance, and only the top-ranked pages are kept.
    async fn rerank_crawled_pages(
        &self,
        topic: &str,
        pages: Vec<CrawledPage>,
        top_k: usize,
    ) -> Result<Vec<CrawledPage>> {
        // If no rerank service or not enough pages, return as-is
        if self.rerank_service.is_none() || pages.len() <= top_k {
            return Ok(pages);
        }

        let rerank_service = self.rerank_service.as_ref().unwrap();
        if !rerank_service.is_enabled() {
            return Ok(pages);
        }

        // Extract text content for reranking
        // Use title + description + truncated markdown for each page
        let documents: Vec<String> = pages
            .iter()
            .map(|page| {
                let title = page.title.as_deref().unwrap_or("");
                let desc = page.description.as_deref().unwrap_or("");
                let content = truncate_content(&page.markdown, 1000);
                format!("{}\n{}\n{}", title, desc, content)
            })
            .collect();

        tracing::debug!("Reranking {} pages for topic: {}", documents.len(), topic);

        // Rerank the documents
        let rerank_request = RerankRequest {
            query: topic.to_string(),
            documents,
            top_k,
        };

        let rerank_results = rerank_service.rerank(rerank_request).await?;

        // Reorder pages based on rerank scores
        let mut reordered_pages: Vec<CrawledPage> = rerank_results
            .iter()
            .filter_map(|result| pages.get(result.index).cloned())
            .collect();

        tracing::info!(
            "Reranked {} pages to {} most relevant for topic",
            pages.len(),
            reordered_pages.len()
        );

        // If reranking returned fewer results than requested, append remaining pages
        if reordered_pages.len() < top_k {
            let reranked_indices: HashSet<usize> = rerank_results.iter().map(|r| r.index).collect();

            for (idx, page) in pages.iter().enumerate() {
                if !reranked_indices.contains(&idx) && reordered_pages.len() < top_k {
                    reordered_pages.push(page.clone());
                }
            }
        }

        Ok(reordered_pages)
    }
}

/// Parse report content into summary and sections
fn parse_report(content: &str) -> (String, Vec<ResearchSection>) {
    let mut sections = Vec::new();
    let mut current_heading: Option<String> = None;
    let mut current_content = String::new();
    let mut summary = String::new();
    let mut in_summary = false;

    for line in content.lines() {
        if line.starts_with("## ") || line.starts_with("# ") {
            // Save previous section
            if let Some(heading) = current_heading.take() {
                sections.push(ResearchSection {
                    heading,
                    content: current_content.trim().to_string(),
                    sources: vec![],
                });
                current_content = String::new();
            }

            let heading = line.trim_start_matches('#').trim().to_string();
            if heading.to_lowercase().contains("summary")
                || heading.to_lowercase().contains("executive")
            {
                in_summary = true;
            } else {
                in_summary = false;
                current_heading = Some(heading);
            }
        } else if in_summary {
            summary.push_str(line);
            summary.push('\n');
        } else {
            current_content.push_str(line);
            current_content.push('\n');
        }
    }

    // Save last section
    if let Some(heading) = current_heading {
        sections.push(ResearchSection {
            heading,
            content: current_content.trim().to_string(),
            sources: vec![],
        });
    }

    // If no explicit summary, use first paragraph
    if summary.is_empty() && !content.is_empty() {
        summary = content
            .lines()
            .take_while(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
    }

    (summary.trim().to_string(), sections)
}

/// Truncate content to a maximum length
fn truncate_content(content: &str, max_chars: usize) -> String {
    if content.len() <= max_chars {
        content.to_string()
    } else {
        format!("{}...", &content[..max_chars])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_report() {
        let content = r#"# Executive Summary

This is the summary.

## Introduction

This is the introduction.

## Main Content

This is the main content.
"#;

        let (summary, sections) = parse_report(content);
        assert!(summary.contains("summary"));
        assert_eq!(sections.len(), 2);
    }
}
