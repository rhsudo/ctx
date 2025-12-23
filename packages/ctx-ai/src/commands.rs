//! High-level commands for AI/RAG operations
//!
//! This module provides the command implementations for the ctx-ai CLI
//! and MCP server.

use crate::debug::{DebugAnalysis, DebugEngine};
use crate::eval::{EvalResult, EvalSet, RagasEvaluator};
use anyhow::{Context, Result};
use ctx_core::config::Config;
use ctx_search::{ReasoningAnswer, ReasoningPipeline, SearchEngine};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::sync::Arc;

/// Options for ask_codebase command
#[derive(Debug, Clone)]
pub struct AskOptions {
    /// Enable HyDE (Hypothetical Document Embeddings)
    pub hyde: bool,
    /// Enable sub-question expansion
    pub expand: bool,
    /// Skip LLM reasoning and return raw results
    pub no_reasoning: bool,
    /// Number of code chunks to retrieve
    pub limit: usize,
    /// Disable reranking
    pub no_rerank: bool,
    /// Session ID for context
    pub session: Option<String>,
    /// Use terse output mode
    pub terse: bool,
}

impl Default for AskOptions {
    fn default() -> Self {
        Self {
            hyde: false,
            expand: false,
            no_reasoning: false,
            limit: 10,
            no_rerank: false,
            session: None,
            terse: false,
        }
    }
}

/// Ask a question about the codebase and get an AI-generated answer
pub async fn ask_codebase(
    question: &str,
    index_name: &str,
    options: AskOptions,
) -> Result<ReasoningAnswer> {
    let config = Config::load(None)?;

    let chat_config = config
        .chat
        .clone()
        .context("Chat configuration not found. Set chat.model and chat.api_key in ctx.toml")?;

    let reasoning_config = config.reasoning.clone();

    let search_engine = Arc::new(SearchEngine::new(config.clone()).await?);
    let pipeline = ReasoningPipeline::new(
        chat_config,
        reasoning_config,
        search_engine,
        index_name.to_string(),
    )?;

    pipeline
        .reason(question, options.hyde, options.expand, options.limit)
        .await
}

/// Ask a question with streaming output
pub async fn ask_codebase_streaming<W: Write>(
    question: &str,
    index_name: &str,
    options: AskOptions,
    writer: &mut W,
) -> Result<ReasoningAnswer> {
    let config = Config::load(None)?;

    let chat_config = config
        .chat
        .clone()
        .context("Chat configuration not found. Set chat.model and chat.api_key in ctx.toml")?;

    let reasoning_config = config.reasoning.clone();

    let search_engine = Arc::new(SearchEngine::new(config.clone()).await?);
    let pipeline = ReasoningPipeline::new(
        chat_config,
        reasoning_config,
        search_engine,
        index_name.to_string(),
    )?;

    pipeline
        .reason_streaming(
            question,
            options.hyde,
            options.expand,
            options.limit,
            writer,
        )
        .await
}

/// Options for debug command
#[derive(Debug, Clone, Default)]
pub struct DebugOptions {
    /// Session ID for context
    pub session: Option<String>,
}

/// Debug an issue by analyzing error messages or symptoms
pub async fn debug_issue(
    description: &str,
    error_text: Option<&str>,
    index_name: &str,
    _options: DebugOptions,
) -> Result<DebugAnalysis> {
    let config = Config::load(None)?;

    let chat_config = config
        .chat
        .clone()
        .context("Chat configuration not found. Set chat.model and chat.api_key in ctx.toml")?;

    let search_engine = Arc::new(SearchEngine::new(config.clone()).await?);
    let debug_engine = DebugEngine::new(chat_config, search_engine, index_name.to_string())?;

    debug_engine.analyze(description, error_text).await
}

/// Debug an issue with streaming output
pub async fn debug_issue_streaming<W: Write>(
    description: &str,
    error_text: Option<&str>,
    index_name: &str,
    _options: DebugOptions,
    writer: &mut W,
) -> Result<DebugAnalysis> {
    let config = Config::load(None)?;

    let chat_config = config
        .chat
        .clone()
        .context("Chat configuration not found. Set chat.model and chat.api_key in ctx.toml")?;

    let search_engine = Arc::new(SearchEngine::new(config.clone()).await?);
    let debug_engine = DebugEngine::new(chat_config, search_engine, index_name.to_string())?;

    debug_engine
        .analyze_streaming(description, error_text, writer)
        .await
}

/// Options for analyze command
#[derive(Debug, Clone)]
pub struct AnalyzeOptions {
    /// Indexes to search
    pub indexes: Option<Vec<String>>,
    /// Auto-discover all indexes
    pub all_indexes: bool,
    /// Perform ephemeral analysis without indexing
    pub ephemeral: bool,
    /// Number of code search results per collection
    pub limit: usize,
}

impl Default for AnalyzeOptions {
    fn default() -> Self {
        Self {
            indexes: None,
            all_indexes: false,
            ephemeral: true,
            limit: 10,
        }
    }
}

/// Log analysis result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogAnalysisResult {
    /// Summary of the log analysis
    pub summary: String,
    /// Error patterns found
    pub error_patterns: Vec<String>,
    /// Related code references
    pub code_references: Vec<CodeRef>,
    /// Suggested actions
    pub suggested_actions: Vec<String>,
}

/// Code reference from log analysis
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeRef {
    pub file_path: String,
    pub line: u32,
    pub relevance: String,
}

/// Analyze logs to identify root causes
pub async fn analyze_logs(
    log_content: &str,
    _options: AnalyzeOptions,
) -> Result<LogAnalysisResult> {
    // For now, return a basic analysis structure
    // The full implementation uses the logs module from ctx
    let _ = log_content;
    Ok(LogAnalysisResult {
        summary: "Log analysis requires full ctx integration".to_string(),
        error_patterns: vec![],
        code_references: vec![],
        suggested_actions: vec!["Run with full ctx cli for complete analysis".to_string()],
    })
}

/// Options for eval command
#[derive(Debug, Clone, Default)]
pub struct EvalOptions {
    /// Path to evaluation set JSON file
    pub eval_set: Option<std::path::PathBuf>,
}

/// Run RAGAS evaluation
pub async fn evaluate_rag(index_name: &str, options: EvalOptions) -> Result<Vec<EvalResult>> {
    let config = Config::load(None)?;
    let _ = index_name; // Index is used for retrieval context, but evaluator works on pre-provided context

    let chat_config = config
        .chat
        .clone()
        .context("Chat configuration not found. Set chat.model and chat.api_key in ctx.toml")?;

    let evaluator = RagasEvaluator::new(&chat_config)?;

    let eval_set = match options.eval_set {
        Some(path) => EvalSet::load(&path)?,
        None => EvalSet::new("default"),
    };

    let (results, _metrics) = evaluator.evaluate_set(&eval_set).await?;
    Ok(results)
}

/// Get a summary of an AI debugging/analysis session
pub async fn get_session_summary(session_id: &str) -> Result<String> {
    // Session management is handled at a higher level
    // For now, return a placeholder
    Ok(format!(
        "Session {} summary not yet implemented",
        session_id
    ))
}

/// Record a debugging attempt for session tracking
pub async fn record_attempt(session_id: &str, description: &str, _success: bool) -> Result<()> {
    // Session management is handled at a higher level
    tracing::debug!(
        "Recording attempt for session {}: {}",
        session_id,
        description
    );
    Ok(())
}
