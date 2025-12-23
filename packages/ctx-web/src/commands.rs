//! High-level commands for web operations
//!
//! This module provides the command implementations for the ctx-web CLI
//! and MCP server.

use anyhow::Result;
use ctx_core::config::Config;
use crate::{ResearchEngine, ResearchReport, SessionManager, WebSearchAnswer, WebSearchEngine};
use serde::{Deserialize, Serialize};

/// Perform a web search and synthesize an answer using AI
pub async fn web_search(
    query: &str,
    include_code_index: bool,
    index_name: Option<&str>,
) -> Result<WebSearchWithAnswer> {
    let config = Config::load(None)?;
    let engine = WebSearchEngine::new(config.clone())?;

    let answer = engine
        .search(query, include_code_index, index_name)
        .await?;

    Ok(WebSearchWithAnswer {
        query: query.to_string(),
        answer,
    })
}

/// Perform a web search with terse output option
pub async fn web_search_terse(
    query: &str,
    include_code_index: bool,
    index_name: Option<&str>,
    terse: bool,
) -> Result<WebSearchWithAnswer> {
    let config = Config::load(None)?;
    let engine = WebSearchEngine::new(config.clone())?;

    let answer = engine
        .search_with_options(query, include_code_index, index_name, terse)
        .await?;

    Ok(WebSearchWithAnswer {
        query: query.to_string(),
        answer,
    })
}

/// Conduct deep research on a topic
pub async fn research(query: &str) -> Result<ResearchResult> {
    let config = Config::load(None)?;
    let engine = ResearchEngine::new(config.clone())?;
    let manager = SessionManager::new();

    let report = engine
        .research(query, false, None, &manager, false)
        .await?;

    Ok(ResearchResult {
        query: query.to_string(),
        report,
    })
}

/// Web search with AI-synthesized answer
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSearchWithAnswer {
    pub query: String,
    pub answer: WebSearchAnswer,
}

/// Research result with report
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchResult {
    pub query: String,
    pub report: ResearchReport,
}
