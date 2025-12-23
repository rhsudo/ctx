//! Web search engine for focused web lookups
//!
//! Performs web searches, crawls results to markdown, indexes content,
//! and synthesizes answers using both web and optionally code knowledge.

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
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use ctx_core::config::Config;
use ctx_search::SearchEngine;

use super::client::{Crawl4AIClient, SearXNGClient};
use super::models::{
    CodeReference, CrawledPage, WebSearchAnswer, WebSearchResult, WebSession, WebSessionConfig,
    WebSource,
};
use super::session::{SessionManager, TaskItem};

const SYNTHESIS_SYSTEM_PROMPT: &str = r#"You are a helpful assistant that synthesizes information from web search results to answer questions.

Guidelines:
- Provide accurate, well-structured answers based on the provided sources
- Cite your sources using [Source N] format where N is the source number
- If sources conflict, note the discrepancy
- If the information is insufficient, say so clearly
- For code-related questions, include relevant code examples from sources
- Be concise but comprehensive"#;

const TERSE_SYNTHESIS_SYSTEM_PROMPT: &str = r#"You are a helpful assistant that provides brief, focused answers.

Output format:
Answer: <one sentence direct answer to the question>

Key Points:
• <key point 1>
• <key point 2>
• <key point 3>
(max 5 bullet points)

Sources: [1], [2], [3] (list source numbers used)

Guidelines:
- Be extremely concise - no explanations or elaboration
- Only include the most essential information
- Each bullet point should be one line maximum"#;

const CATEGORY_SELECTION_PROMPT: &str = r#"You are a search category classifier. Given a search query, select the most appropriate SearXNG categories.

Available categories:
- general: General web search (news, weather, everyday topics, non-technical questions)
- it: IT/Technology (programming, software, APIs, technical documentation, code examples)
- science: Scientific topics (research papers, academic content)
- images: Image search
- videos: Video content
- news: Current news and events
- map: Geographic/location queries
- music: Music-related content
- files: File downloads
- social_media: Social media content

Rules:
1. Choose 1-2 categories maximum for focused results
2. For programming/code questions, use "it"
3. For general knowledge (weather, sports, cooking, etc.), use "general"
4. For current events, use "news" or "general"
5. Avoid mixing "general" with "it" unless the query explicitly spans both domains

Output ONLY the category names, comma-separated, nothing else.
Example outputs:
- general
- it
- general,news
- science"#;

/// Progress callback for web search operations
pub type ProgressCallback = Box<dyn Fn(&str) + Send + Sync>;

/// Engine for performing focused web searches
pub struct WebSearchEngine {
    searxng: SearXNGClient,
    crawl4ai: Crawl4AIClient,
    search_engine: Option<Arc<SearchEngine>>,
    client: Option<Client<OpenAIConfig>>,
    config: Config,
}

impl WebSearchEngine {
    /// Create a new web search engine
    pub fn new(config: Config) -> Result<Self> {
        let searxng = SearXNGClient::new(&config.web.searxng_url)?;
        let crawl4ai =
            Crawl4AIClient::new(&config.web.crawl4ai_url, config.web.crawl_timeout_secs)?;

        // Create LLM client if chat is configured
        let client = if let Some(ref chat_config) = config.chat {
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

            Some(Client::with_config(openai_config).with_http_client(http_client))
        } else {
            None
        };

        Ok(Self {
            searxng,
            crawl4ai,
            search_engine: None,
            client,
            config,
        })
    }

    /// Create with an existing search engine for code index access
    pub fn with_search_engine(config: Config, search_engine: Arc<SearchEngine>) -> Result<Self> {
        let mut engine = Self::new(config)?;
        engine.search_engine = Some(search_engine);
        Ok(engine)
    }

    /// Check if web services are available
    pub async fn health_check(&self) -> Result<(bool, bool)> {
        let searxng_ok = self.searxng.health_check().await.unwrap_or(false);
        let crawl4ai_ok = self.crawl4ai.health_check().await.unwrap_or(false);
        Ok((searxng_ok, crawl4ai_ok))
    }

    /// Use LLM to select appropriate search categories for a query
    async fn select_categories(&self, query: &str) -> Result<Vec<String>> {
        let client = match self.client.as_ref() {
            Some(c) => c,
            None => {
                // Fall back to default categories if no LLM configured
                return Ok(self.config.web.search.default_categories.clone());
            }
        };

        let chat_config = self.config.chat.as_ref().unwrap();

        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(CATEGORY_SELECTION_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(format!("Query: {}", query))
                .build()?
                .into(),
        ];

        let request = CreateChatCompletionRequestArgs::default()
            .model(&chat_config.model)
            .messages(messages)
            .max_tokens(50u32)
            .build()?;

        let response = client
            .chat()
            .create(request)
            .await
            .context("Failed to select search categories")?;

        let content = response
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .unwrap_or_else(|| "general".to_string());

        let categories: Vec<String> = content
            .split(',')
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();

        if categories.is_empty() {
            Ok(vec!["general".to_string()])
        } else {
            tracing::info!("LLM selected categories for '{}': {:?}", query, categories);
            Ok(categories)
        }
    }

    /// Perform a web search and return synthesized answer
    pub async fn search(
        &self,
        query: &str,
        include_code_index: bool,
        index_name: Option<&str>,
    ) -> Result<WebSearchAnswer> {
        self.search_with_progress(query, include_code_index, index_name, None)
            .await
    }

    /// Perform a web search with options including terse mode
    pub async fn search_with_options(
        &self,
        query: &str,
        include_code_index: bool,
        index_name: Option<&str>,
        terse: bool,
    ) -> Result<WebSearchAnswer> {
        self.search_internal(query, include_code_index, index_name, None, terse)
            .await
    }

    /// Perform a web search with progress callback (used by CLI)
    pub async fn search_with_progress(
        &self,
        query: &str,
        include_code_index: bool,
        index_name: Option<&str>,
        progress: Option<&ProgressCallback>,
    ) -> Result<WebSearchAnswer> {
        self.search_internal(query, include_code_index, index_name, progress, false)
            .await
    }

    /// Perform a web search with progress callback and terse mode (used by CLI)
    pub async fn search_with_progress_terse(
        &self,
        query: &str,
        include_code_index: bool,
        index_name: Option<&str>,
        progress: Option<&ProgressCallback>,
        terse: bool,
    ) -> Result<WebSearchAnswer> {
        self.search_internal(query, include_code_index, index_name, progress, terse)
            .await
    }

    /// Internal search implementation with all options
    async fn search_internal(
        &self,
        query: &str,
        include_code_index: bool,
        index_name: Option<&str>,
        progress: Option<&ProgressCallback>,
        terse: bool,
    ) -> Result<WebSearchAnswer> {
        let report_progress = |msg: &str| {
            if let Some(cb) = &progress {
                cb(msg);
            }
        };

        // Select categories using LLM if enabled, otherwise use defaults
        report_progress("🤔 Selecting search categories...");
        let categories = if self.config.web.search.smart_categories && self.client.is_some() {
            self.select_categories(query).await.unwrap_or_else(|e| {
                tracing::warn!("Failed to select categories: {}, using defaults", e);
                self.config.web.search.default_categories.clone()
            })
        } else {
            self.config.web.search.default_categories.clone()
        };
        report_progress(&format!("📂 Using categories: {}", categories.join(", ")));

        let session_config = WebSessionConfig {
            max_results_per_query: self.config.web.max_results_per_query,
            max_concurrent_crawls: self.config.web.max_concurrent_crawls,
            crawl_timeout_secs: self.config.web.crawl_timeout_secs,
            relevance_threshold: self.config.web.relevance_threshold,
            categories,
            persist: false,
        };

        let session = WebSession::new(query, session_config);
        let manager = SessionManager::new();

        // Add initial tasks
        manager.add_task(TaskItem::new("search", &format!("Search: {}", query)));
        manager.add_task(TaskItem::new("crawl", "Crawl search results"));
        manager.add_task(TaskItem::new("synthesize", "Synthesize answer"));

        // Perform web search
        report_progress("🔎 Searching the web...");
        manager.start_task("search");
        let search_results = self
            .searxng
            .search(
                query,
                &session.config.categories,
                session.config.max_results_per_query,
            )
            .await
            .context("Web search failed")?;
        manager.complete_task("search");
        report_progress(&format!("📋 Found {} results", search_results.len()));

        // Filter by relevance threshold
        let filtered_results: Vec<WebSearchResult> = search_results
            .into_iter()
            .filter(|r| r.score >= session.config.relevance_threshold)
            .collect();

        if filtered_results.is_empty() {
            report_progress("⚠️  No relevant results found");
            return Ok(WebSearchAnswer {
                answer: "No relevant web results found for your query.".to_string(),
                web_sources: vec![],
                code_references: vec![],
                queries_used: vec![query.to_string()],
            });
        }

        report_progress(&format!(
            "✅ {} results passed relevance filter",
            filtered_results.len()
        ));

        // Crawl URLs to get full content
        report_progress(&format!("🕷️  Crawling {} URLs...", filtered_results.len()));
        manager.start_task("crawl");
        let urls: Vec<String> = filtered_results.iter().map(|r| r.url.clone()).collect();

        // Report individual URL crawling
        let mut crawled_pages = Vec::new();
        for (i, url) in urls.iter().enumerate() {
            report_progress(&format!(
                "   [{}/{}] {}",
                i + 1,
                urls.len(),
                truncate_url(url, 60)
            ));
            let page = self
                .crawl4ai
                .crawl_to_markdown(url)
                .await
                .unwrap_or_else(|e| CrawledPage {
                    url: url.clone(),
                    title: None,
                    markdown: String::new(),
                    description: None,
                    crawled_at: chrono::Utc::now(),
                    success: false,
                    error: Some(e.to_string()),
                });
            crawled_pages.push(page);
        }
        manager.complete_task("crawl");

        // Filter successful crawls
        let successful_pages: Vec<&CrawledPage> =
            crawled_pages.iter().filter(|p| p.success).collect();

        let failed_count = crawled_pages.len() - successful_pages.len();
        if failed_count > 0 {
            report_progress(&format!("⚠️  {} URLs failed to crawl", failed_count));
        }
        report_progress(&format!(
            "✅ {} pages crawled successfully",
            successful_pages.len()
        ));

        if successful_pages.is_empty() {
            // Fall back to snippets from search results
            report_progress("📝 Using search snippets (crawling failed)...");
            return self
                .synthesize_from_snippets_internal(
                    query,
                    &filtered_results,
                    include_code_index,
                    index_name,
                    progress,
                    terse,
                )
                .await;
        }

        // Get code references if requested
        let code_references = if include_code_index {
            report_progress("📚 Searching local code index...");
            if let (Some(search_engine), Some(name)) = (&self.search_engine, index_name) {
                let results = search_engine.search(name, query, 5).await?;
                report_progress(&format!("   Found {} code references", results.len()));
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
            }
        } else {
            vec![]
        };

        // Synthesize answer
        report_progress("🧠 Synthesizing answer...");
        manager.start_task("synthesize");

        let answer = self
            .synthesize_answer(query, &successful_pages, &code_references, terse)
            .await?;

        manager.complete_task("synthesize");

        // Build web sources
        let web_sources: Vec<WebSource> = successful_pages
            .iter()
            .map(|p| WebSource {
                url: p.url.clone(),
                title: p.title.clone().unwrap_or_else(|| "Untitled".to_string()),
                excerpt: p.markdown.chars().take(200).collect(),
            })
            .collect();

        Ok(WebSearchAnswer {
            answer,
            web_sources,
            code_references,
            queries_used: vec![query.to_string()],
        })
    }

    /// Perform a web search with streaming output (CLI only, not for MCP)
    pub fn search_streaming<'a>(
        &'a self,
        query: &'a str,
        include_code_index: bool,
        index_name: Option<&'a str>,
        progress: Option<&'a ProgressCallback>,
        writer: &'a mut dyn std::io::Write,
    ) -> impl std::future::Future<Output = Result<WebSearchAnswer>> + 'a {
        self.search_streaming_impl(query, include_code_index, index_name, progress, writer)
    }

    async fn search_streaming_impl(
        &self,
        query: &str,
        include_code_index: bool,
        index_name: Option<&str>,
        progress: Option<&ProgressCallback>,
        writer: &mut dyn std::io::Write,
    ) -> Result<WebSearchAnswer> {
        let report_progress = |msg: &str| {
            if let Some(cb) = &progress {
                cb(msg);
            }
        };

        // Select categories using LLM if enabled, otherwise use defaults
        report_progress("🤔 Selecting search categories...");
        let categories = if self.config.web.search.smart_categories && self.client.is_some() {
            self.select_categories(query).await.unwrap_or_else(|e| {
                tracing::warn!("Failed to select categories: {}, using defaults", e);
                self.config.web.search.default_categories.clone()
            })
        } else {
            self.config.web.search.default_categories.clone()
        };
        report_progress(&format!("📂 Using categories: {}", categories.join(", ")));

        let session_config = WebSessionConfig {
            max_results_per_query: self.config.web.max_results_per_query,
            max_concurrent_crawls: self.config.web.max_concurrent_crawls,
            crawl_timeout_secs: self.config.web.crawl_timeout_secs,
            relevance_threshold: self.config.web.relevance_threshold,
            categories,
            persist: false,
        };

        let session = WebSession::new(query, session_config);
        let manager = SessionManager::new();

        // Add initial tasks
        manager.add_task(TaskItem::new("search", &format!("Search: {}", query)));
        manager.add_task(TaskItem::new("crawl", "Crawl search results"));
        manager.add_task(TaskItem::new("synthesize", "Synthesize answer"));

        // Perform web search
        report_progress("🔎 Searching the web...");
        manager.start_task("search");
        let search_results = self
            .searxng
            .search(
                query,
                &session.config.categories,
                session.config.max_results_per_query,
            )
            .await
            .context("Web search failed")?;
        manager.complete_task("search");
        report_progress(&format!("📋 Found {} results", search_results.len()));

        // Filter by relevance threshold
        let filtered_results: Vec<WebSearchResult> = search_results
            .into_iter()
            .filter(|r| r.score >= session.config.relevance_threshold)
            .collect();

        if filtered_results.is_empty() {
            report_progress("⚠️  No relevant results found");
            return Ok(WebSearchAnswer {
                answer: "No relevant web results found for your query.".to_string(),
                web_sources: vec![],
                code_references: vec![],
                queries_used: vec![query.to_string()],
            });
        }

        report_progress(&format!(
            "✅ {} results passed relevance filter",
            filtered_results.len()
        ));

        // Crawl URLs to get full content
        report_progress(&format!("🕷️  Crawling {} URLs...", filtered_results.len()));
        manager.start_task("crawl");
        let urls: Vec<String> = filtered_results.iter().map(|r| r.url.clone()).collect();

        // Report individual URL crawling
        let mut crawled_pages = Vec::new();
        for (i, url) in urls.iter().enumerate() {
            report_progress(&format!(
                "   [{}/{}] {}",
                i + 1,
                urls.len(),
                truncate_url(url, 60)
            ));
            let page = self
                .crawl4ai
                .crawl_to_markdown(url)
                .await
                .unwrap_or_else(|e| CrawledPage {
                    url: url.clone(),
                    title: None,
                    markdown: String::new(),
                    description: None,
                    crawled_at: chrono::Utc::now(),
                    success: false,
                    error: Some(e.to_string()),
                });
            crawled_pages.push(page);
        }
        manager.complete_task("crawl");

        // Filter successful crawls
        let successful_pages: Vec<&CrawledPage> =
            crawled_pages.iter().filter(|p| p.success).collect();

        let failed_count = crawled_pages.len() - successful_pages.len();
        if failed_count > 0 {
            report_progress(&format!("⚠️  {} URLs failed to crawl", failed_count));
        }
        report_progress(&format!(
            "✅ {} pages crawled successfully",
            successful_pages.len()
        ));

        if successful_pages.is_empty() {
            // Fall back to snippets from search results
            report_progress("📝 Using search snippets (crawling failed)...");
            return self
                .synthesize_from_snippets_streaming(
                    query,
                    &filtered_results,
                    include_code_index,
                    index_name,
                    progress,
                    writer,
                )
                .await;
        }

        // Get code references if requested
        let code_references = if include_code_index {
            report_progress("📚 Searching local code index...");
            if let (Some(search_engine), Some(name)) = (&self.search_engine, index_name) {
                let results = search_engine.search(name, query, 5).await?;
                report_progress(&format!("   Found {} code references", results.len()));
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
            }
        } else {
            vec![]
        };

        // Synthesize answer with streaming
        report_progress("🧠 Synthesizing answer...");
        manager.start_task("synthesize");

        let answer = self
            .synthesize_answer_streaming(query, &successful_pages, &code_references, Some(writer))
            .await?;

        manager.complete_task("synthesize");

        // Build web sources
        let web_sources: Vec<WebSource> = successful_pages
            .iter()
            .map(|p| WebSource {
                url: p.url.clone(),
                title: p.title.clone().unwrap_or_else(|| "Untitled".to_string()),
                excerpt: p.markdown.chars().take(200).collect(),
            })
            .collect();

        Ok(WebSearchAnswer {
            answer,
            web_sources,
            code_references,
            queries_used: vec![query.to_string()],
        })
    }

    /// Synthesize answer from crawled pages
    async fn synthesize_answer(
        &self,
        query: &str,
        pages: &[&CrawledPage],
        code_refs: &[CodeReference],
        terse: bool,
    ) -> Result<String> {
        let client = self
            .client
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Chat configuration required for answer synthesis"))?;

        let chat_config = self.config.chat.as_ref().unwrap();

        // Build context from pages
        let mut context = String::new();
        for (i, page) in pages.iter().enumerate() {
            context.push_str(&format!(
                "## Source {} - {}\nURL: {}\n\n{}\n\n---\n\n",
                i + 1,
                page.title.as_deref().unwrap_or("Untitled"),
                page.url,
                truncate_content(&page.markdown, 2000)
            ));
        }

        // Add code references if present
        if !code_refs.is_empty() {
            context.push_str("\n## Code References\n\n");
            for (i, code) in code_refs.iter().enumerate() {
                context.push_str(&format!(
                    "### {} (lines {}-{})\n```\n{}\n```\n\n",
                    code.file_path, code.start_line, code.end_line, code.content
                ));

                if i >= 2 {
                    // Limit code refs in context
                    break;
                }
            }
        }

        // Use terse prompt when requested
        let system_prompt = if terse {
            TERSE_SYNTHESIS_SYSTEM_PROMPT
        } else {
            SYNTHESIS_SYSTEM_PROMPT
        };

        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(system_prompt)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(format!(
                    "## Sources\n\n{}\n\n## Question\n\n{}",
                    context, query
                ))
                .build()?
                .into(),
        ];

        let request = CreateChatCompletionRequestArgs::default()
            .model(&chat_config.model)
            .messages(messages)
            .build()?;

        let response = client
            .chat()
            .create(request)
            .await
            .context("Failed to synthesize answer")?;

        let answer = response
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .unwrap_or_else(|| "Unable to synthesize answer.".to_string());

        Ok(answer)
    }

    /// Synthesize answer from crawled pages with streaming output
    async fn synthesize_answer_streaming(
        &self,
        query: &str,
        pages: &[&CrawledPage],
        code_refs: &[CodeReference],
        mut writer: Option<&mut dyn std::io::Write>,
    ) -> Result<String> {
        let client = self
            .client
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Chat configuration required for answer synthesis"))?;

        let chat_config = self.config.chat.as_ref().unwrap();

        // Build context from pages
        let mut context = String::new();
        for (i, page) in pages.iter().enumerate() {
            context.push_str(&format!(
                "## Source {} - {}\nURL: {}\n\n{}\n\n---\n\n",
                i + 1,
                page.title.as_deref().unwrap_or("Untitled"),
                page.url,
                truncate_content(&page.markdown, 2000)
            ));
        }

        // Add code references if present
        if !code_refs.is_empty() {
            context.push_str("\n## Code References\n\n");
            for (i, code) in code_refs.iter().enumerate() {
                context.push_str(&format!(
                    "### {} (lines {}-{})\n```\n{}\n```\n\n",
                    code.file_path, code.start_line, code.end_line, code.content
                ));

                if i >= 2 {
                    break;
                }
            }
        }

        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(SYNTHESIS_SYSTEM_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(format!(
                    "## Sources\n\n{}\n\n## Question\n\n{}",
                    context, query
                ))
                .build()?
                .into(),
        ];

        let request = CreateChatCompletionRequestArgs::default()
            .model(&chat_config.model)
            .messages(messages)
            .stream(true)
            .build()?;

        let mut stream = client.chat().create_stream(request).await?;

        let mut full_answer = String::new();

        while let Some(result) = stream.next().await {
            match result {
                Ok(response) => {
                    for choice in response.choices {
                        if let Some(content) = choice.delta.content {
                            full_answer.push_str(&content);
                            if let Some(ref mut w) = writer {
                                let _ = w.write_all(content.as_bytes());
                                let _ = w.flush();
                            }
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("Stream error: {}", e);
                    break;
                }
            }
        }

        if full_answer.is_empty() {
            full_answer = "Unable to synthesize answer.".to_string();
        }

        Ok(full_answer)
    }

    /// Synthesize answer from search snippets - internal implementation with terse mode
    async fn synthesize_from_snippets_internal(
        &self,
        query: &str,
        results: &[WebSearchResult],
        include_code_index: bool,
        index_name: Option<&str>,
        progress: Option<&ProgressCallback>,
        terse: bool,
    ) -> Result<WebSearchAnswer> {
        let report_progress = |msg: &str| {
            if let Some(cb) = &progress {
                cb(msg);
            }
        };

        let client = self
            .client
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Chat configuration required for answer synthesis"))?;

        let chat_config = self.config.chat.as_ref().unwrap();

        // Build context from snippets
        let mut context = String::new();
        for (i, result) in results.iter().enumerate() {
            context.push_str(&format!(
                "## Source {} - {}\nURL: {}\n\n{}\n\n---\n\n",
                i + 1,
                result.title,
                result.url,
                result.content
            ));
        }

        // Get code references if requested
        let code_references = if include_code_index {
            report_progress("📚 Searching local code index...");
            if let (Some(search_engine), Some(name)) = (&self.search_engine, index_name) {
                let search_results = search_engine.search(name, query, 5).await?;
                report_progress(&format!(
                    "   Found {} code references",
                    search_results.len()
                ));
                search_results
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
            }
        } else {
            vec![]
        };

        report_progress("🧠 Synthesizing answer from snippets...");

        // Use terse prompt when requested
        let system_prompt = if terse {
            TERSE_SYNTHESIS_SYSTEM_PROMPT
        } else {
            SYNTHESIS_SYSTEM_PROMPT
        };

        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(system_prompt)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(format!(
                    "## Sources (snippets only)\n\n{}\n\n## Question\n\n{}",
                    context, query
                ))
                .build()?
                .into(),
        ];

        let request = CreateChatCompletionRequestArgs::default()
            .model(&chat_config.model)
            .messages(messages)
            .build()?;

        let response = client
            .chat()
            .create(request)
            .await
            .context("Failed to synthesize answer from snippets")?;

        let answer = response
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .unwrap_or_else(|| "Unable to synthesize answer.".to_string());

        let web_sources: Vec<WebSource> = results
            .iter()
            .map(|r| WebSource {
                url: r.url.clone(),
                title: r.title.clone(),
                excerpt: r.content.chars().take(200).collect(),
            })
            .collect();

        Ok(WebSearchAnswer {
            answer,
            web_sources,
            code_references,
            queries_used: vec![query.to_string()],
        })
    }

    /// Synthesize answer from search snippets with streaming (CLI only)
    async fn synthesize_from_snippets_streaming(
        &self,
        query: &str,
        results: &[WebSearchResult],
        include_code_index: bool,
        index_name: Option<&str>,
        progress: Option<&ProgressCallback>,
        writer: &mut dyn std::io::Write,
    ) -> Result<WebSearchAnswer> {
        let report_progress = |msg: &str| {
            if let Some(cb) = &progress {
                cb(msg);
            }
        };

        let client = self
            .client
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Chat configuration required for answer synthesis"))?;

        let chat_config = self.config.chat.as_ref().unwrap();

        // Build context from snippets
        let mut context = String::new();
        for (i, result) in results.iter().enumerate() {
            context.push_str(&format!(
                "## Source {} - {}\nURL: {}\n\n{}\n\n---\n\n",
                i + 1,
                result.title,
                result.url,
                result.content
            ));
        }

        // Get code references if requested
        let code_references = if include_code_index {
            report_progress("📚 Searching local code index...");
            if let (Some(search_engine), Some(name)) = (&self.search_engine, index_name) {
                let search_results = search_engine.search(name, query, 5).await?;
                report_progress(&format!(
                    "   Found {} code references",
                    search_results.len()
                ));
                search_results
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
            }
        } else {
            vec![]
        };

        report_progress("🧠 Synthesizing answer from snippets (streaming)...");

        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(SYNTHESIS_SYSTEM_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(format!(
                    "## Sources (snippets only)\n\n{}\n\n## Question\n\n{}",
                    context, query
                ))
                .build()?
                .into(),
        ];

        let request = CreateChatCompletionRequestArgs::default()
            .model(&chat_config.model)
            .messages(messages)
            .stream(true)
            .build()?;

        let mut stream = client.chat().create_stream(request).await?;
        let mut full_answer = String::new();

        while let Some(result) = stream.next().await {
            match result {
                Ok(response) => {
                    for choice in response.choices {
                        if let Some(content) = choice.delta.content {
                            full_answer.push_str(&content);
                            let _ = writer.write_all(content.as_bytes());
                            let _ = writer.flush();
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("Stream error: {}", e);
                    break;
                }
            }
        }

        if full_answer.is_empty() {
            full_answer = "Unable to synthesize answer.".to_string();
        }

        let web_sources: Vec<WebSource> = results
            .iter()
            .map(|r| WebSource {
                url: r.url.clone(),
                title: r.title.clone(),
                excerpt: r.content.chars().take(200).collect(),
            })
            .collect();

        Ok(WebSearchAnswer {
            answer: full_answer,
            web_sources,
            code_references,
            queries_used: vec![query.to_string()],
        })
    }

    /// Get the session manager (for displaying progress)
    pub fn create_session_manager(&self) -> SessionManager {
        SessionManager::new()
    }
}

/// Truncate content to a maximum length
fn truncate_content(content: &str, max_chars: usize) -> String {
    if content.len() <= max_chars {
        content.to_string()
    } else {
        format!("{}...", &content[..max_chars])
    }
}

/// Truncate URL for display
fn truncate_url(url: &str, max_len: usize) -> String {
    if url.len() <= max_len {
        url.to_string()
    } else {
        format!("{}...", &url[..max_len.saturating_sub(3)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_truncate_content() {
        assert_eq!(truncate_content("hello", 10), "hello");
        assert_eq!(truncate_content("hello world", 5), "hello...");
    }
}
