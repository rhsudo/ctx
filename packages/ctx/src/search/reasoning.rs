//! RAG reasoning pipeline for code Q&A
//!
//! This module provides a reasoning pipeline that:
//! - Transforms queries using HyDE and sub-question generation (Phase 3)
//! - Retrieves relevant code context
//! - Generates answers using LLM (Phase 4)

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
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use crate::config::{ChatConfig, ReasoningConfig};
use crate::search::{SearchEngine, SearchResult};

/// Answer from the reasoning pipeline
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReasoningAnswer {
    /// The generated answer
    pub answer: String,
    /// Retrieved code context that informed the answer
    pub context: Vec<SearchResult>,
    /// Sub-questions generated (if enabled)
    pub sub_questions: Vec<String>,
    /// Whether HyDE was used
    pub used_hyde: bool,
    /// The hypothetical document generated (if HyDE was used)
    pub hypothetical_doc: Option<String>,
}

/// Query transformation result
#[derive(Debug, Clone)]
pub struct TransformedQuery {
    /// The original query
    pub original: String,
    /// Transformed queries to execute
    pub queries: Vec<String>,
    /// Sub-questions generated
    pub sub_questions: Vec<String>,
    /// Hypothetical document (for HyDE)
    pub hypothetical_doc: Option<String>,
}

const HYDE_SYSTEM_PROMPT: &str = r#"You are a code generation assistant. Given a question about a codebase, generate a hypothetical code snippet that would answer the question.

The code should be realistic and representative of what might exist in the codebase. Include:
- Function/method signatures
- Key logic that addresses the question
- Relevant comments or docstrings

Only output the code, no explanations."#;

const SUBQUESTION_SYSTEM_PROMPT: &str = r#"You are a query decomposition assistant. Given a complex question about a codebase, break it down into 2-4 simpler, focused sub-questions.

Each sub-question should:
- Target a specific aspect of the original question
- Be searchable in a codebase
- Help build toward answering the main question

Output each sub-question on a new line, prefixed with "- "."#;

const ANSWER_SYSTEM_PROMPT: &str = r#"You are a code analysis assistant. Answer the user's question based on the provided code context.

Guidelines:
- Be specific and reference file paths and line numbers when relevant
- If the context doesn't contain enough information, say so
- Structure your answer clearly with sections if needed
- Include code snippets from the context to support your answer"#;

/// RAG reasoning pipeline for answering questions about code
pub struct ReasoningPipeline {
    client: Client<OpenAIConfig>,
    chat_config: ChatConfig,
    reasoning_config: ReasoningConfig,
    search_engine: Arc<SearchEngine>,
    index_name: String,
}

impl ReasoningPipeline {
    /// Create a new reasoning pipeline
    pub fn new(
        chat_config: ChatConfig,
        reasoning_config: ReasoningConfig,
        search_engine: Arc<SearchEngine>,
        index_name: String,
    ) -> Result<Self> {
        let mut openai_config = OpenAIConfig::default();

        if let Some(ref api_base) = chat_config.api_base {
            openai_config = openai_config.with_api_base(api_base);
        }

        if let Some(ref api_key) = chat_config.api_key {
            openai_config = openai_config.with_api_key(api_key);
        }

        // Create HTTP client with longer timeout for LLM calls (5 minutes)
        let http_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(300))
            .build()?;

        let client = Client::with_config(openai_config).with_http_client(http_client);

        Ok(Self {
            client,
            chat_config,
            reasoning_config,
            search_engine,
            index_name,
        })
    }

    /// Get the model to use for reasoning
    fn get_model(&self) -> &str {
        self.reasoning_config
            .prompt_model
            .as_deref()
            .unwrap_or(&self.chat_config.model)
    }

    /// Generate a hypothetical document using HyDE
    pub async fn generate_hypothetical_document(&self, query: &str) -> Result<String> {
        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(HYDE_SYSTEM_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(format!("Question: {}", query))
                .build()?
                .into(),
        ];

        let request = CreateChatCompletionRequestArgs::default()
            .model(self.get_model())
            .messages(messages)
            .max_tokens(500u32)
            .build()?;

        let response = self
            .client
            .chat()
            .create(request)
            .await
            .context("Failed to generate hypothetical document")?;

        let content = response
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .unwrap_or_default();

        if content.trim().is_empty() {
            tracing::warn!(
                "HyDE generation returned empty content for query: {}",
                query
            );
        }

        Ok(content)
    }

    /// Generate sub-questions from a complex query
    pub async fn generate_subquestions(&self, query: &str) -> Result<Vec<String>> {
        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(SUBQUESTION_SYSTEM_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(format!("Question: {}", query))
                .build()?
                .into(),
        ];

        let request = CreateChatCompletionRequestArgs::default()
            .model(self.get_model())
            .messages(messages)
            .max_tokens(300u32)
            .build()?;

        let response = self
            .client
            .chat()
            .create(request)
            .await
            .context("Failed to generate sub-questions")?;

        let content = response
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .unwrap_or_default();

        // Parse sub-questions from the response
        let sub_questions: Vec<String> = content
            .lines()
            .filter_map(|line| {
                let trimmed = line.trim();
                if trimmed.starts_with("- ")
                    || trimmed.starts_with("* ")
                    || trimmed.starts_with("1.")
                    || trimmed.starts_with("2.")
                    || trimmed.starts_with("3.")
                    || trimmed.starts_with("4.")
                {
                    Some(trimmed[2..].trim().to_string())
                } else if !trimmed.is_empty() && !trimmed.starts_with('#') {
                    Some(trimmed.to_string())
                } else {
                    None
                }
            })
            .filter(|q| !q.is_empty())
            .take(4) // Max 4 sub-questions
            .collect();

        Ok(sub_questions)
    }

    /// Transform a query using configured strategies
    pub async fn transform_query(
        &self,
        query: &str,
        use_hyde: bool,
        use_subquestions: bool,
    ) -> Result<TransformedQuery> {
        let mut queries = vec![query.to_string()];
        let mut sub_questions = Vec::new();
        let mut hypothetical_doc = None;

        // Generate sub-questions if enabled
        if use_subquestions {
            sub_questions = self.generate_subquestions(query).await?;
            // Only add non-empty sub-questions
            queries.extend(
                sub_questions
                    .iter()
                    .filter(|q| !q.trim().is_empty())
                    .cloned(),
            );
        }

        // Generate hypothetical document if HyDE is enabled
        if use_hyde {
            let hyde_doc = self.generate_hypothetical_document(query).await?;
            // Only add if non-empty
            if !hyde_doc.trim().is_empty() {
                hypothetical_doc = Some(hyde_doc.clone());
                queries.push(hyde_doc);
            }
        }

        // Filter out any empty queries that may have been added
        queries.retain(|q| !q.trim().is_empty());

        Ok(TransformedQuery {
            original: query.to_string(),
            queries,
            sub_questions,
            hypothetical_doc,
        })
    }

    /// Generate an answer from retrieved context
    pub async fn generate_answer(&self, query: &str, context: &[SearchResult]) -> Result<String> {
        self.generate_answer_with_session(query, context, None)
            .await
    }

    /// Generate an answer from retrieved context with optional session context
    pub async fn generate_answer_with_session(
        &self,
        query: &str,
        context: &[SearchResult],
        session_context: Option<&str>,
    ) -> Result<String> {
        let system_prompt = self
            .reasoning_config
            .system_prompt
            .as_deref()
            .unwrap_or(ANSWER_SYSTEM_PROMPT);

        // Format context for the LLM
        let context_str = self.format_context(context);

        // Build user prompt with optional session context
        let user_prompt = if let Some(session_ctx) = session_context {
            format!(
                "## Session Context\n\nThe following is context from the current debugging/exploration session. Use it to understand what has already been searched, discovered, and tried.\n\n{}\n\n## Code Context\n\n{}\n\n## Question\n\n{}",
                session_ctx, context_str, query
            )
        } else {
            format!(
                "## Code Context\n\n{}\n\n## Question\n\n{}",
                context_str, query
            )
        };

        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(system_prompt)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(user_prompt)
                .build()?
                .into(),
        ];

        let request = CreateChatCompletionRequestArgs::default()
            .model(self.get_model())
            .messages(messages)
            .build()?;

        let response = self
            .client
            .chat()
            .create(request)
            .await
            .context("Failed to generate answer")?;

        let answer = response
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .unwrap_or_else(|| "Unable to generate answer.".to_string());

        Ok(answer)
    }

    /// Generate an answer with streaming output to a writer
    pub async fn generate_answer_streaming(
        &self,
        query: &str,
        context: &[SearchResult],
        session_context: Option<&str>,
        writer: &mut dyn Write,
    ) -> Result<String> {
        let system_prompt = self
            .reasoning_config
            .system_prompt
            .as_deref()
            .unwrap_or(ANSWER_SYSTEM_PROMPT);

        let context_str = self.format_context(context);

        let user_prompt = if let Some(session_ctx) = session_context {
            format!(
                "## Session Context\n\nThe following is context from the current debugging/exploration session. Use it to understand what has already been searched, discovered, and tried.\n\n{}\n\n## Code Context\n\n{}\n\n## Question\n\n{}",
                session_ctx, context_str, query
            )
        } else {
            format!(
                "## Code Context\n\n{}\n\n## Question\n\n{}",
                context_str, query
            )
        };

        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(system_prompt)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(user_prompt)
                .build()?
                .into(),
        ];

        let request = CreateChatCompletionRequestArgs::default()
            .model(self.get_model())
            .messages(messages)
            .stream(true)
            .build()?;

        let mut stream = self.client.chat().create_stream(request).await?;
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
            full_answer = "Unable to generate answer.".to_string();
        }

        Ok(full_answer)
    }

    /// Format search results as context for the LLM
    fn format_context(&self, results: &[SearchResult]) -> String {
        let mut output = String::new();
        let max_chunks = self.reasoning_config.max_context_chunks;
        let max_tokens = self.reasoning_config.max_context_tokens;
        let mut token_estimate = 0;

        for (i, result) in results.iter().enumerate() {
            if i >= max_chunks {
                break;
            }

            // Rough token estimate (4 chars per token)
            let chunk_tokens = result.content.len() / 4;
            if token_estimate + chunk_tokens > max_tokens {
                output.push_str(&format!(
                    "\n... (truncated, {} more results)\n",
                    results.len() - i
                ));
                break;
            }

            output.push_str(&format!(
                "### {} (lines {}-{})\n",
                result.file_path, result.start_line, result.end_line
            ));

            if let Some(ref lang) = result.language {
                output.push_str(&format!("```{}\n", lang));
            } else {
                output.push_str("```\n");
            }

            output.push_str(&result.content);
            if !result.content.ends_with('\n') {
                output.push('\n');
            }
            output.push_str("```\n\n");

            token_estimate += chunk_tokens;
        }

        output
    }

    /// Full reasoning pipeline: transform, retrieve, generate
    pub async fn reason(
        &self,
        query: &str,
        use_hyde: bool,
        use_subquestions: bool,
        limit: usize,
    ) -> Result<ReasoningAnswer> {
        self.reason_with_session(query, use_hyde, use_subquestions, limit, None)
            .await
    }

    /// Full reasoning pipeline with optional session context
    ///
    /// The session_context parameter should be a formatted string containing
    /// relevant session history (use Session::format_for_prompt()).
    pub async fn reason_with_session(
        &self,
        query: &str,
        use_hyde: bool,
        use_subquestions: bool,
        limit: usize,
        session_context: Option<&str>,
    ) -> Result<ReasoningAnswer> {
        // Transform the query
        let transformed = self
            .transform_query(query, use_hyde, use_subquestions)
            .await?;

        // Search with all queries and merge results
        let mut all_results: Vec<SearchResult> = Vec::new();
        let mut seen_keys = std::collections::HashSet::new();

        for search_query in &transformed.queries {
            let results = self
                .search_engine
                .search(&self.index_name, search_query, limit)
                .await?;

            for result in results {
                let key = format!("{}:{}", result.file_path, result.start_line);
                if seen_keys.insert(key) {
                    all_results.push(result);
                }
            }
        }

        // Sort by score and take top results
        all_results.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        all_results.truncate(self.reasoning_config.max_context_chunks);

        // Generate answer with session context
        let answer = self
            .generate_answer_with_session(query, &all_results, session_context)
            .await?;

        Ok(ReasoningAnswer {
            answer,
            context: all_results,
            sub_questions: transformed.sub_questions,
            used_hyde: use_hyde,
            hypothetical_doc: transformed.hypothetical_doc,
        })
    }

    /// Full reasoning pipeline with streaming output
    pub async fn reason_streaming(
        &self,
        query: &str,
        use_hyde: bool,
        use_subquestions: bool,
        limit: usize,
        writer: &mut dyn Write,
    ) -> Result<ReasoningAnswer> {
        self.reason_streaming_with_session(query, use_hyde, use_subquestions, limit, None, writer)
            .await
    }

    /// Full reasoning pipeline with streaming output and session context
    pub async fn reason_streaming_with_session(
        &self,
        query: &str,
        use_hyde: bool,
        use_subquestions: bool,
        limit: usize,
        session_context: Option<&str>,
        writer: &mut dyn Write,
    ) -> Result<ReasoningAnswer> {
        // Transform the query
        let transformed = self
            .transform_query(query, use_hyde, use_subquestions)
            .await?;

        // Search with all queries and merge results
        let mut all_results: Vec<SearchResult> = Vec::new();
        let mut seen_keys = std::collections::HashSet::new();

        for search_query in &transformed.queries {
            let results = self
                .search_engine
                .search(&self.index_name, search_query, limit)
                .await?;

            for result in results {
                let key = format!("{}:{}", result.file_path, result.start_line);
                if seen_keys.insert(key) {
                    all_results.push(result);
                }
            }
        }

        // Sort by score and take top results
        all_results.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        all_results.truncate(self.reasoning_config.max_context_chunks);

        // Generate answer with streaming
        let answer = self
            .generate_answer_streaming(query, &all_results, session_context, writer)
            .await?;

        Ok(ReasoningAnswer {
            answer,
            context: all_results,
            sub_questions: transformed.sub_questions,
            used_hyde: use_hyde,
            hypothetical_doc: transformed.hypothetical_doc,
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_format_context() {
        // Test would require mock setup
    }
}
