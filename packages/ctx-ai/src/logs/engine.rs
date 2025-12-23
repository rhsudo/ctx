//! Log analysis engine for root cause analysis

use anyhow::{Context, Result};
use async_openai::{
    config::OpenAIConfig,
    types::{
        ChatCompletionRequestAssistantMessageArgs, ChatCompletionRequestMessage,
        ChatCompletionRequestSystemMessageArgs, ChatCompletionRequestUserMessageArgs,
        ChatCompletionTool, ChatCompletionToolArgs, ChatCompletionToolType,
        CreateChatCompletionRequestArgs, FunctionObjectArgs,
    },
    Client,
};
use futures::StreamExt;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::debug::{InvestigationStep, LikelyCause};
use ctx_core::config::ChatConfig;
use ctx_core::types::CodeReference;
use ctx_search::{QueryContext, SearchEngine, SearchResult};

use super::models::{Correlation, LogAnalysis, LogEntry, LogLevel, LogReference, TimelineEvent};
use super::parser::LogParser;

const LOG_ANALYSIS_SYSTEM_PROMPT: &str = r#"You are a distributed systems debugging assistant that performs root cause analysis using logs and source code.

Your task is to:
1. Analyze the provided log entries to understand what happened
2. Identify patterns, errors, and anomalies across services
3. Search the codebase for relevant source code
4. Correlate events across time and services
5. Identify likely root causes with supporting evidence

You have access to these tools:
- `search_code`: Search indexed codebases for relevant source code
- `get_file`: Read the full content of a specific file

Guidelines for log analysis:
- Focus on ERROR and WARN level entries first
- Look for patterns in timestamps - what happened before each error?
- Trace distributed request flows using trace IDs when available
- Consider cascading failures - one service's error may cause others
- Look for resource exhaustion, timeouts, connection failures
- Search for error messages, function names, and stack traces in code
- Identify the first error in a sequence - it's often the root cause

When providing your analysis, structure it as:
1. Summary: One sentence describing the most likely root cause
2. Timeline: Key events in chronological order
3. Likely Causes: Ranked by confidence with evidence
4. Investigation Steps: Concrete next steps

Be specific with file paths, line numbers, and timestamps when referencing code or logs."#;

/// Engine for analyzing logs and correlating with code
pub struct LogAnalysisEngine {
    client: Client<OpenAIConfig>,
    config: ChatConfig,
    search_engine: Arc<SearchEngine>,
    parser: LogParser,
    index_names: Vec<String>,
}

impl LogAnalysisEngine {
    pub fn new(
        chat_config: ChatConfig,
        search_engine: Arc<SearchEngine>,
        index_names: Vec<String>,
    ) -> Result<Self> {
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

        Ok(Self {
            client,
            config: chat_config,
            search_engine,
            parser: LogParser::default(),
            index_names,
        })
    }

    /// Analyze logs from a file or directory
    pub async fn analyze_path(&self, path: &Path) -> Result<LogAnalysis> {
        let entries = if path.is_dir() {
            self.parse_directory(path)?
        } else {
            self.parser.parse_file(path)?
        };

        self.analyze_entries(&entries).await
    }

    /// Analyze log content from a string
    pub async fn analyze_content(&self, content: &str, source: &str) -> Result<LogAnalysis> {
        let entries = self.parser.parse_content(content, source, None)?;
        self.analyze_entries(&entries).await
    }

    /// Analyze parsed log entries
    pub async fn analyze_entries(&self, entries: &[LogEntry]) -> Result<LogAnalysis> {
        if entries.is_empty() {
            return Ok(LogAnalysis {
                summary: "No log entries to analyze".to_string(),
                ..Default::default()
            });
        }

        // Pre-process: find errors, build timeline, extract correlations
        let error_entries: Vec<_> = entries.iter().filter(|e| e.is_error()).collect();
        let timeline = self.build_preliminary_timeline(entries);
        let correlations = self.extract_correlations(entries);

        // Build the analysis prompt
        let user_message =
            self.build_analysis_prompt(entries, &error_entries, &timeline, &correlations);

        let mut messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(LOG_ANALYSIS_SYSTEM_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(user_message)
                .build()?
                .into(),
        ];

        let tools = vec![self.create_search_tool()?, self.create_get_file_tool()?];
        let mut all_code_refs: Vec<CodeReference> = Vec::new();
        let mut iterations = 0;

        // Agentic loop
        loop {
            if iterations >= self.config.max_iterations {
                tracing::debug!(
                    "Reached maximum iterations ({}), synthesizing answer",
                    self.config.max_iterations
                );
                break;
            }

            let request = CreateChatCompletionRequestArgs::default()
                .model(&self.config.model)
                .messages(messages.clone())
                .tools(tools.clone())
                .build()?;

            let response = self
                .client
                .chat()
                .create(request)
                .await
                .context("Failed to call chat completion API")?;

            let choice = response
                .choices
                .into_iter()
                .next()
                .ok_or_else(|| anyhow::anyhow!("No response from chat model"))?;

            if let Some(tool_calls) = choice.message.tool_calls {
                for tool_call in tool_calls {
                    let args: Value =
                        serde_json::from_str(&tool_call.function.arguments).unwrap_or_default();

                    let result = match tool_call.function.name.as_str() {
                        "search_code" => {
                            let query = args
                                .get("query")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default();
                            let limit =
                                args.get("limit").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
                            let index = args.get("index").and_then(|v| v.as_str());

                            tracing::debug!("Log analysis search: \"{}\"", query);

                            // Search specified index or all indexes
                            let results = self.search_indexes(query, limit, index).await?;

                            for result in &results {
                                all_code_refs.push(CodeReference::from_search_result(
                                    result.file_path.clone(),
                                    result.start_line,
                                    result.end_line,
                                    result.content.clone(),
                                    result.language.clone(),
                                ));
                            }

                            self.format_search_results(&results)
                        }
                        "get_file" => {
                            let path = args
                                .get("path")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default();

                            tracing::debug!("Log analysis get_file: \"{}\"", path);

                            match self.search_engine.get_file(path, None, None).await {
                                Ok(file_content) => {
                                    format!("File: {}\n\n{}", path, file_content.content)
                                }
                                Err(e) => format!("Error reading file: {}", e),
                            }
                        }
                        _ => "Unknown tool".to_string(),
                    };

                    messages.push(
                        ChatCompletionRequestAssistantMessageArgs::default()
                            .tool_calls(vec![tool_call.clone()])
                            .build()?
                            .into(),
                    );

                    messages.push(ChatCompletionRequestMessage::Tool(
                        async_openai::types::ChatCompletionRequestToolMessageArgs::default()
                            .tool_call_id(tool_call.id)
                            .content(result)
                            .build()?,
                    ));
                }
                iterations += 1;
            } else {
                let answer = choice
                    .message
                    .content
                    .unwrap_or_else(|| "Unable to analyze logs.".to_string());

                return self.build_analysis_result(
                    &answer,
                    entries,
                    all_code_refs,
                    timeline,
                    correlations,
                );
            }
        }

        // Final synthesis if we hit max iterations
        messages.push(
            ChatCompletionRequestUserMessageArgs::default()
                .content(
                    "Based on your investigation, please provide your final analysis now with:\n\
                     1. A one-line summary\n\
                     2. Timeline of key events\n\
                     3. Likely causes (ranked by confidence)\n\
                     4. Investigation steps",
                )
                .build()?
                .into(),
        );

        let final_request = CreateChatCompletionRequestArgs::default()
            .model(&self.config.model)
            .messages(messages)
            .build()?;

        let final_response = self.client.chat().create(final_request).await?;

        let answer = final_response
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .unwrap_or_else(|| "Unable to analyze logs.".to_string());

        self.build_analysis_result(&answer, entries, all_code_refs, timeline, correlations)
    }

    /// Analyze logs from a file or directory with streaming output
    pub async fn analyze_path_streaming(
        &self,
        path: &Path,
        writer: &mut dyn Write,
    ) -> Result<LogAnalysis> {
        let entries = if path.is_dir() {
            self.parse_directory(path)?
        } else {
            self.parser.parse_file(path)?
        };

        self.analyze_entries_streaming(&entries, writer).await
    }

    /// Analyze log content from a string with streaming output
    pub async fn analyze_content_streaming(
        &self,
        content: &str,
        source: &str,
        writer: &mut dyn Write,
    ) -> Result<LogAnalysis> {
        let entries = self.parser.parse_content(content, source, None)?;
        self.analyze_entries_streaming(&entries, writer).await
    }

    /// Analyze parsed log entries with streaming output
    pub async fn analyze_entries_streaming(
        &self,
        entries: &[LogEntry],
        writer: &mut dyn Write,
    ) -> Result<LogAnalysis> {
        if entries.is_empty() {
            return Ok(LogAnalysis {
                summary: "No log entries to analyze".to_string(),
                ..Default::default()
            });
        }

        let error_entries: Vec<_> = entries.iter().filter(|e| e.is_error()).collect();
        let timeline = self.build_preliminary_timeline(entries);
        let correlations = self.extract_correlations(entries);

        let user_message =
            self.build_analysis_prompt(entries, &error_entries, &timeline, &correlations);

        let mut messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(LOG_ANALYSIS_SYSTEM_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(user_message)
                .build()?
                .into(),
        ];

        let tools = vec![self.create_search_tool()?, self.create_get_file_tool()?];
        let mut all_code_refs: Vec<CodeReference> = Vec::new();
        let mut iterations = 0;

        // Agentic loop (tool calls are not streamed)
        loop {
            if iterations >= self.config.max_iterations {
                tracing::debug!(
                    "Reached maximum iterations ({}), synthesizing with streaming",
                    self.config.max_iterations
                );
                break;
            }

            let request = CreateChatCompletionRequestArgs::default()
                .model(&self.config.model)
                .messages(messages.clone())
                .tools(tools.clone())
                .build()?;

            let response = self
                .client
                .chat()
                .create(request)
                .await
                .context("Failed to call chat completion API")?;

            let choice = response
                .choices
                .into_iter()
                .next()
                .ok_or_else(|| anyhow::anyhow!("No response from chat model"))?;

            if let Some(tool_calls) = choice.message.tool_calls {
                for tool_call in tool_calls {
                    let args: Value =
                        serde_json::from_str(&tool_call.function.arguments).unwrap_or_default();

                    let result = match tool_call.function.name.as_str() {
                        "search_code" => {
                            let query = args
                                .get("query")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default();
                            let limit =
                                args.get("limit").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
                            let index = args.get("index").and_then(|v| v.as_str());

                            tracing::debug!("Log analysis search: \"{}\"", query);

                            let results = self.search_indexes(query, limit, index).await?;

                            for result in &results {
                                all_code_refs.push(CodeReference::from_search_result(
                                    result.file_path.clone(),
                                    result.start_line,
                                    result.end_line,
                                    result.content.clone(),
                                    result.language.clone(),
                                ));
                            }

                            self.format_search_results(&results)
                        }
                        "get_file" => {
                            let path = args
                                .get("path")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default();

                            tracing::debug!("Log analysis get_file: \"{}\"", path);

                            match self.search_engine.get_file(path, None, None).await {
                                Ok(file_content) => {
                                    format!("File: {}\n\n{}", path, file_content.content)
                                }
                                Err(e) => format!("Error reading file: {}", e),
                            }
                        }
                        _ => "Unknown tool".to_string(),
                    };

                    messages.push(
                        ChatCompletionRequestAssistantMessageArgs::default()
                            .tool_calls(vec![tool_call.clone()])
                            .build()?
                            .into(),
                    );

                    messages.push(ChatCompletionRequestMessage::Tool(
                        async_openai::types::ChatCompletionRequestToolMessageArgs::default()
                            .tool_call_id(tool_call.id)
                            .content(result)
                            .build()?,
                    ));
                }
                iterations += 1;
            } else {
                let answer = choice
                    .message
                    .content
                    .unwrap_or_else(|| "Unable to analyze logs.".to_string());

                let _ = writer.write_all(answer.as_bytes());
                let _ = writer.flush();

                return self.build_analysis_result(
                    &answer,
                    entries,
                    all_code_refs,
                    timeline,
                    correlations,
                );
            }
        }

        // Stream the final synthesis
        messages.push(
            ChatCompletionRequestUserMessageArgs::default()
                .content(
                    "Based on your investigation, please provide your final analysis now with:\n\
                     1. A one-line summary\n\
                     2. Timeline of key events\n\
                     3. Likely causes (ranked by confidence)\n\
                     4. Investigation steps",
                )
                .build()?
                .into(),
        );

        let final_request = CreateChatCompletionRequestArgs::default()
            .model(&self.config.model)
            .messages(messages)
            .stream(true)
            .build()?;

        let mut stream = self.client.chat().create_stream(final_request).await?;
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
            full_answer = "Unable to analyze logs.".to_string();
        }

        self.build_analysis_result(&full_answer, entries, all_code_refs, timeline, correlations)
    }

    /// Parse all log files in a directory
    fn parse_directory(&self, dir: &Path) -> Result<Vec<LogEntry>> {
        let mut all_entries = Vec::new();

        for entry in walkdir::WalkDir::new(dir)
            .follow_links(true)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let path = entry.path();
            if path.is_file() {
                // Check if it looks like a log file
                if let Some(ext) = path.extension() {
                    let ext = ext.to_string_lossy().to_lowercase();
                    if ["log", "txt", "json", "jsonl"].contains(&ext.as_str()) {
                        match self.parser.parse_file(path) {
                            Ok(entries) => all_entries.extend(entries),
                            Err(e) => tracing::warn!("Failed to parse {}: {}", path.display(), e),
                        }
                    }
                } else if path
                    .file_name()
                    .map(|n| n.to_string_lossy().contains("log"))
                    .unwrap_or(false)
                {
                    match self.parser.parse_file(path) {
                        Ok(entries) => all_entries.extend(entries),
                        Err(e) => tracing::warn!("Failed to parse {}: {}", path.display(), e),
                    }
                }
            }
        }

        // Sort by timestamp if available
        all_entries.sort_by(|a, b| match (&a.timestamp, &b.timestamp) {
            (Some(ta), Some(tb)) => ta.cmp(tb),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });

        Ok(all_entries)
    }

    /// Build preliminary timeline from log entries
    fn build_preliminary_timeline(&self, entries: &[LogEntry]) -> Vec<TimelineEvent> {
        entries
            .iter()
            .filter(|e| e.is_error() || e.level == LogLevel::Warn)
            .take(50) // Limit to avoid overwhelming the LLM
            .map(|e| TimelineEvent {
                timestamp: e.timestamp,
                description: e.message.chars().take(200).collect(),
                service: e.service.clone(),
                level: e.level,
                log_ref: LogReference::from(e),
            })
            .collect()
    }

    /// Extract correlations from log entries
    fn extract_correlations(&self, entries: &[LogEntry]) -> Vec<Correlation> {
        let mut correlations = Vec::new();

        // Group by trace ID
        let mut trace_groups: HashMap<String, Vec<&LogEntry>> = HashMap::new();
        for entry in entries {
            if let Some(ref trace_id) = entry.trace_id {
                trace_groups
                    .entry(trace_id.clone())
                    .or_default()
                    .push(entry);
            }
        }

        // Create correlations for multi-service traces
        for (trace_id, group) in trace_groups {
            if group.len() > 1 {
                let services: Vec<_> = group.iter().filter_map(|e| e.service.as_ref()).collect();
                let unique_services: std::collections::HashSet<_> = services.into_iter().collect();

                if unique_services.len() > 1 {
                    correlations.push(Correlation {
                        correlation_type: "trace_id".to_string(),
                        key: trace_id,
                        entries: group.iter().map(|e| LogReference::from(*e)).collect(),
                        description: format!("Request spanning {} services", unique_services.len()),
                    });
                }
            }
        }

        correlations
    }

    /// Search across configured indexes
    async fn search_indexes(
        &self,
        query: &str,
        limit: usize,
        specific_index: Option<&str>,
    ) -> Result<Vec<SearchResult>> {
        let indexes = if let Some(idx) = specific_index {
            vec![idx.to_string()]
        } else {
            self.index_names.clone()
        };

        // Use log analysis context for log-to-code correlation
        let context = QueryContext::for_log_analysis();
        let mut all_results = Vec::new();
        for index_name in &indexes {
            match self
                .search_engine
                .search_with_context(index_name, query, limit, &context)
                .await
            {
                Ok(results) => all_results.extend(results),
                Err(e) => tracing::warn!("Search in {} failed: {}", index_name, e),
            }
        }

        // Sort by score and deduplicate
        all_results.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        // Deduplicate by file_path + start_line
        let mut seen = std::collections::HashSet::new();
        all_results.retain(|r| {
            let key = format!("{}:{}", r.file_path, r.start_line);
            seen.insert(key)
        });

        all_results.truncate(limit);
        Ok(all_results)
    }

    /// Build the analysis prompt from log data
    fn build_analysis_prompt(
        &self,
        entries: &[LogEntry],
        errors: &[&LogEntry],
        timeline: &[TimelineEvent],
        correlations: &[Correlation],
    ) -> String {
        let mut prompt = String::new();

        // Summary statistics
        prompt.push_str("## Log Analysis Request\n\n");
        prompt.push_str(&format!("Total entries: {}\n", entries.len()));
        prompt.push_str(&format!("Error entries: {}\n", errors.len()));

        let services: std::collections::HashSet<_> =
            entries.iter().filter_map(|e| e.service.as_ref()).collect();
        if !services.is_empty() {
            prompt.push_str(&format!(
                "Services: {}\n",
                services.into_iter().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        prompt.push('\n');

        // Error entries (most important)
        if !errors.is_empty() {
            prompt.push_str("## Error Entries\n\n");
            for (i, entry) in errors.iter().take(20).enumerate() {
                prompt.push_str(&format!("{}. ", i + 1));
                if let Some(ts) = entry.timestamp {
                    prompt.push_str(&format!("[{}] ", ts.format("%Y-%m-%d %H:%M:%S")));
                }
                if let Some(ref svc) = entry.service {
                    prompt.push_str(&format!("[{}] ", svc));
                }
                prompt.push_str(&format!("{}: {}\n", entry.level, entry.message));
                prompt.push_str(&format!(
                    "   Source: {}:{}\n",
                    entry.source_file, entry.line_number
                ));
            }
            prompt.push('\n');
        }

        // Timeline summary
        if !timeline.is_empty() {
            prompt.push_str("## Event Timeline\n\n");
            for event in timeline.iter().take(30) {
                if let Some(ts) = event.timestamp {
                    prompt.push_str(&format!("{} ", ts.format("%H:%M:%S%.3f")));
                }
                if let Some(ref svc) = event.service {
                    prompt.push_str(&format!("[{}] ", svc));
                }
                prompt.push_str(&format!("{}: {}\n", event.level, event.description));
            }
            prompt.push('\n');
        }

        // Cross-service correlations
        if !correlations.is_empty() {
            prompt.push_str("## Cross-Service Correlations\n\n");
            for corr in correlations.iter().take(10) {
                prompt.push_str(&format!(
                    "- {} ({}): {}\n",
                    corr.correlation_type, corr.key, corr.description
                ));
            }
            prompt.push('\n');
        }

        // Available indexes for searching
        if !self.index_names.is_empty() {
            prompt.push_str(&format!(
                "## Available Codebase Indexes\n\n{}\n\n",
                self.index_names.join(", ")
            ));
        }

        prompt.push_str("Please analyze these logs to identify the root cause. Search the codebase for relevant source code to understand why these errors occurred.");

        prompt
    }

    fn create_search_tool(&self) -> Result<ChatCompletionTool> {
        let function = FunctionObjectArgs::default()
            .name("search_code")
            .description(
                "Search indexed codebases for relevant source code. \
                 Returns code chunks with file paths and line numbers.",
            )
            .parameters(json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "The search query - describe what you're looking for (error messages, function names, etc.)"
                    },
                    "limit": {
                        "type": "number",
                        "description": "Maximum number of results to return (default: 5)"
                    },
                    "index": {
                        "type": "string",
                        "description": "Optional: specific index to search (otherwise searches all)"
                    }
                },
                "required": ["query"]
            }))
            .build()?;

        Ok(ChatCompletionToolArgs::default()
            .r#type(ChatCompletionToolType::Function)
            .function(function)
            .build()?)
    }

    fn create_get_file_tool(&self) -> Result<ChatCompletionTool> {
        let function = FunctionObjectArgs::default()
            .name("get_file")
            .description("Get the full content of a file by its path.")
            .parameters(json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "The file path to read"
                    }
                },
                "required": ["path"]
            }))
            .build()?;

        Ok(ChatCompletionToolArgs::default()
            .r#type(ChatCompletionToolType::Function)
            .function(function)
            .build()?)
    }

    fn format_search_results(&self, results: &[SearchResult]) -> String {
        if results.is_empty() {
            return "No results found.".to_string();
        }

        let mut output = String::new();
        for (i, result) in results.iter().enumerate() {
            output.push_str(&format!(
                "Result {}: {} (lines {}-{}) [score: {:.3}]\n",
                i + 1,
                result.file_path,
                result.start_line,
                result.end_line,
                result.score
            ));

            if let Some(lang) = &result.language {
                output.push_str(&format!("Language: {}\n", lang));
            }

            output.push_str("```\n");
            output.push_str(&result.content);
            if !result.content.ends_with('\n') {
                output.push('\n');
            }
            output.push_str("```\n\n");
        }
        output
    }

    fn build_analysis_result(
        &self,
        response: &str,
        entries: &[LogEntry],
        code_refs: Vec<CodeReference>,
        timeline: Vec<TimelineEvent>,
        correlations: Vec<Correlation>,
    ) -> Result<LogAnalysis> {
        let summary = self.extract_summary(response);
        let likely_causes = self.extract_likely_causes(response);
        let investigation_steps = self.extract_investigation_steps(response);

        // Build relevant logs from error entries
        let relevant_logs: Vec<LogReference> = entries
            .iter()
            .filter(|e| e.is_error())
            .take(20)
            .map(LogReference::from)
            .collect();

        // Deduplicate code references
        let mut seen = std::collections::HashSet::new();
        let relevant_code: Vec<CodeReference> = code_refs
            .into_iter()
            .filter(|r| {
                let key = format!("{}:{}", r.file_path, r.start_line);
                seen.insert(key)
            })
            .collect();

        Ok(LogAnalysis {
            summary,
            timeline,
            likely_causes,
            relevant_code,
            relevant_logs,
            cross_service_correlations: correlations,
            investigation_steps,
        })
    }

    fn extract_summary(&self, response: &str) -> String {
        for line in response.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if trimmed.to_lowercase().starts_with("summary:") {
                return trimmed
                    .strip_prefix("summary:")
                    .or_else(|| trimmed.strip_prefix("Summary:"))
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|| trimmed.to_string());
            }
            if !trimmed.starts_with('-') && !trimmed.starts_with('*') && !trimmed.starts_with("1.")
            {
                return trimmed.to_string();
            }
        }
        "Unable to determine root cause from available logs.".to_string()
    }

    fn extract_likely_causes(&self, response: &str) -> Vec<LikelyCause> {
        let mut causes = Vec::new();
        let mut in_causes_section = false;
        let mut current_cause: Option<(String, Vec<String>)> = None;

        for line in response.lines() {
            let trimmed = line.trim();

            if trimmed.to_lowercase().contains("likely cause")
                || trimmed.to_lowercase().contains("root cause")
                || trimmed.to_lowercase().contains("potential cause")
            {
                in_causes_section = true;
                continue;
            }

            if in_causes_section
                && (trimmed.to_lowercase().starts_with("investigation")
                    || trimmed.to_lowercase().starts_with("next step")
                    || trimmed.to_lowercase().starts_with("timeline")
                    || trimmed.to_lowercase().starts_with("## "))
            {
                if let Some((desc, evidence)) = current_cause.take() {
                    causes.push(LikelyCause {
                        description: desc,
                        confidence: 1.0 - (causes.len() as f32 * 0.15).min(0.6),
                        evidence,
                    });
                }
                in_causes_section = false;
                continue;
            }

            if in_causes_section {
                if trimmed.starts_with('-')
                    || trimmed.starts_with('*')
                    || trimmed
                        .chars()
                        .next()
                        .map(|c| c.is_ascii_digit())
                        .unwrap_or(false)
                {
                    if let Some((desc, evidence)) = current_cause.take() {
                        causes.push(LikelyCause {
                            description: desc,
                            confidence: 1.0 - (causes.len() as f32 * 0.15).min(0.6),
                            evidence,
                        });
                    }
                    let desc = trimmed
                        .trim_start_matches(|c: char| {
                            c == '-' || c == '*' || c.is_ascii_digit() || c == '.' || c == ')'
                        })
                        .trim()
                        .to_string();
                    current_cause = Some((desc, Vec::new()));
                } else if !trimmed.is_empty() {
                    if let Some((_, ref mut evidence)) = current_cause {
                        evidence.push(trimmed.to_string());
                    }
                }
            }
        }

        if let Some((desc, evidence)) = current_cause.take() {
            causes.push(LikelyCause {
                description: desc,
                confidence: 1.0 - (causes.len() as f32 * 0.15).min(0.6),
                evidence,
            });
        }

        if causes.is_empty() {
            causes.push(LikelyCause {
                description: "See analysis for details".to_string(),
                confidence: 0.5,
                evidence: vec![response.lines().take(3).collect::<Vec<_>>().join(" ")],
            });
        }

        causes
    }

    fn extract_investigation_steps(&self, response: &str) -> Vec<InvestigationStep> {
        let mut steps = Vec::new();
        let mut in_steps_section = false;

        for line in response.lines() {
            let trimmed = line.trim();

            if trimmed.to_lowercase().contains("investigation step")
                || trimmed.to_lowercase().contains("next step")
                || trimmed.to_lowercase().contains("debugging step")
                || trimmed.to_lowercase().contains("recommended step")
            {
                in_steps_section = true;
                continue;
            }

            if in_steps_section
                && (trimmed
                    .chars()
                    .next()
                    .map(|c| c.is_ascii_digit())
                    .unwrap_or(false)
                    || trimmed.starts_with('-')
                    || trimmed.starts_with('*'))
            {
                let action = trimmed
                    .trim_start_matches(|c: char| {
                        c == '-' || c == '*' || c.is_ascii_digit() || c == '.' || c == ')'
                    })
                    .trim()
                    .to_string();

                if !action.is_empty() {
                    steps.push(InvestigationStep {
                        step: (steps.len() + 1) as u32,
                        action,
                        rationale: String::new(),
                    });
                }
            }
        }

        if steps.is_empty() {
            steps.push(InvestigationStep {
                step: 1,
                action: "Review the error entries and their timestamps".to_string(),
                rationale: "Understanding the sequence of events".to_string(),
            });
            steps.push(InvestigationStep {
                step: 2,
                action: "Check the source code at the referenced locations".to_string(),
                rationale: "Finding the code path that led to the error".to_string(),
            });
            steps.push(InvestigationStep {
                step: 3,
                action: "Trace the request flow using trace IDs if available".to_string(),
                rationale: "Understanding cross-service interactions".to_string(),
            });
        }

        steps
    }
}
