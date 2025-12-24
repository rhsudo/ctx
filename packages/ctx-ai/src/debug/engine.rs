//! Debug engine for root cause analysis
//!
//! This module implements the multi-phase analysis loop that:
//! 1. Parses the error input to extract structured information
//! 2. Performs targeted searches based on extracted context
//! 3. Uses an LLM to synthesize findings into root cause hypotheses
//! 4. Provides structured output with likely causes and investigation steps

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
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

use ctx_agent::{ProcessingConfig, ProcessingPhase, ProcessingTask, ProcessingTracker};
use ctx_core::config::ChatConfig;
use ctx_core::types::CodeReference;
use ctx_search::{classify_query_type, QueryContext, SearchEngine, SearchResult};

use super::error_parser::{ErrorParser, ParsedError};

/// A likely cause identified during debugging
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LikelyCause {
    /// Description of the potential cause
    pub description: String,
    /// Confidence level (0.0 to 1.0)
    pub confidence: f32,
    /// Supporting evidence (code references, reasoning)
    pub evidence: Vec<String>,
}

/// A suggested investigation step
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InvestigationStep {
    /// Step number
    pub step: u32,
    /// What to investigate
    pub action: String,
    /// Why this step is recommended
    pub rationale: String,
}

/// Structured result from debug analysis
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DebugAnalysis {
    /// One-line summary of the likely issue
    pub summary: String,
    /// Ranked list of potential root causes
    pub likely_causes: Vec<LikelyCause>,
    /// Code references grouped by relevance
    pub relevant_code: Vec<CodeReference>,
    /// Suggested next steps for debugging
    pub investigation_steps: Vec<InvestigationStep>,
    /// Files that may be indirectly involved
    pub related_files: Vec<String>,
    /// The parsed error information
    pub parsed_error: ParsedError,
}

const DEBUG_SYSTEM_PROMPT: &str = r#"You are a debugging assistant that performs root cause analysis on codebases.

Your task is to:
1. Analyze the error/symptom provided by the user
2. Search the codebase for relevant code that could be causing the issue
3. Identify likely root causes with supporting evidence
4. Suggest investigation steps

You have access to these tools:
- `search_code`: Semantic search over the indexed codebase
- `get_file`: Read the full content of a specific file

Guidelines for debugging:
- Start by searching for code related to the error message, function names, or file paths mentioned
- If you find a file of interest, use get_file to see the full context
- Look for patterns like: error handling, edge cases, state management, race conditions
- Consider both direct causes (the line that threw) and indirect causes (data validation, initialization)
- Trace the flow backwards from the error to find the root cause
- Don't just find where the error occurs - find WHY it occurs

When providing your analysis, structure it as:
1. Summary: One sentence describing the most likely issue
2. Likely Causes: List potential root causes ranked by confidence, with evidence
3. Investigation Steps: Concrete next steps for the developer

Be specific with file paths and line numbers when referencing code."#;

/// Engine for debugging issues in a codebase
pub struct DebugEngine {
    client: Client<OpenAIConfig>,
    config: ChatConfig,
    search_engine: Arc<SearchEngine>,
    index_name: String,
    error_parser: ErrorParser,
    processing: Option<Arc<Mutex<ProcessingTracker>>>,
}

impl DebugEngine {
    pub fn new(
        chat_config: ChatConfig,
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
            config: chat_config,
            search_engine,
            index_name,
            error_parser: ErrorParser::new(),
            processing: None,
        })
    }

    /// Create with processing tracking enabled
    pub fn with_processing(
        chat_config: ChatConfig,
        search_engine: Arc<SearchEngine>,
        index_name: String,
        root_dir: impl AsRef<Path>,
    ) -> Result<Self> {
        let mut engine = Self::new(chat_config, search_engine, index_name)?;
        let tracker = ProcessingTracker::new(root_dir, ProcessingConfig::default());
        engine.processing = Some(Arc::new(Mutex::new(tracker)));
        Ok(engine)
    }

    /// Create with custom processing configuration
    pub fn with_processing_config(
        chat_config: ChatConfig,
        search_engine: Arc<SearchEngine>,
        index_name: String,
        root_dir: impl AsRef<Path>,
        processing_config: ProcessingConfig,
    ) -> Result<Self> {
        let mut engine = Self::new(chat_config, search_engine, index_name)?;
        let tracker = ProcessingTracker::new(root_dir, processing_config);
        engine.processing = Some(Arc::new(Mutex::new(tracker)));
        Ok(engine)
    }

    /// Get the processing tracker
    pub fn processing(&self) -> Option<Arc<Mutex<ProcessingTracker>>> {
        self.processing.clone()
    }

    /// Analyze an issue and provide root cause analysis
    pub async fn analyze(
        &self,
        description: &str,
        error_text: Option<&str>,
    ) -> Result<DebugAnalysis> {
        self.analyze_with_session(description, error_text, None)
            .await
    }

    /// Analyze an issue with optional session context for debugging continuity
    ///
    /// The session_context parameter should contain formatted session history
    /// including previous searches, discovered symbols, tried approaches, and failures.
    pub async fn analyze_with_session(
        &self,
        description: &str,
        error_text: Option<&str>,
        session_context: Option<&str>,
    ) -> Result<DebugAnalysis> {
        // Parse the error if provided, otherwise parse the description
        let input_to_parse = error_text.unwrap_or(description);
        let parsed_error = self.error_parser.parse(input_to_parse);

        // Initialize processing if enabled
        if let Some(ref processing) = self.processing {
            let mut tracker = processing.lock().await;
            if tracker.is_enabled() {
                // Build a request summary for processing
                let request = if let Some(err) = error_text {
                    format!("Debug: {}\n\nError: {}", description, err)
                } else {
                    format!("Debug: {}", description)
                };
                tracker.initialize(request).await?;

                // Set up tasks for the debug workflow
                let tasks = vec![
                    ProcessingTask::new("1", "Parse error context", "Parsing error context"),
                    ProcessingTask::new("2", "Search for relevant code", "Searching for relevant code"),
                    ProcessingTask::new("3", "Analyze findings", "Analyzing findings"),
                    ProcessingTask::new("4", "Synthesize root cause", "Synthesizing root cause"),
                ];
                tracker.set_tasks(tasks).await?;
                tracker.set_phase(ProcessingPhase::Planning).await?;
                tracker.complete_task("1").await?;
                tracker.set_phase(ProcessingPhase::Execution).await?;
                tracker.start_task("2").await?;
            }
        }

        // Build the initial prompt with parsed error context and session context
        let user_message = self.build_user_message_with_session(
            description,
            error_text,
            &parsed_error,
            session_context,
        );

        let mut messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(DEBUG_SYSTEM_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(user_message)
                .build()?
                .into(),
        ];

        let tools = vec![self.create_search_tool()?, self.create_get_file_tool()?];
        let mut all_references: Vec<CodeReference> = Vec::new();
        let mut related_files: Vec<String> = Vec::new();
        let mut iterations = 0;

        // Agentic loop: let the LLM search and analyze
        loop {
            if iterations >= self.config.max_iterations {
                tracing::debug!(
                    "Reached maximum iterations ({}), synthesizing answer",
                    self.config.max_iterations
                );
                break;
            }

            // Log iteration progress
            if let Some(ref processing) = self.processing {
                let mut tracker = processing.lock().await;
                if tracker.is_enabled() {
                    tracker
                        .log_progress(format!(
                            "Iteration {}/{}",
                            iterations + 1,
                            self.config.max_iterations
                        ))
                        .await?;
                }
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

            // Check if the model wants to call a tool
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

                            tracing::debug!("Debug search: \"{}\"", query);

                            // Use debug context with appropriate query type
                            let mut context = QueryContext::for_debug();
                            context.query_type = classify_query_type(query);
                            let results = self
                                .search_engine
                                .search_with_context(&self.index_name, query, limit, &context)
                                .await?;

                            // Collect references
                            for result in &results {
                                all_references.push(CodeReference::from_search_result(
                                    result.file_path.clone(),
                                    result.start_line,
                                    result.end_line,
                                    result.content.clone(),
                                    result.language.clone(),
                                ));
                                if !related_files.contains(&result.file_path) {
                                    related_files.push(result.file_path.clone());
                                }
                            }

                            // Record tool call in processing
                            if let Some(ref processing) = self.processing {
                                let mut tracker = processing.lock().await;
                                if tracker.is_enabled() {
                                    let key_findings = if results.is_empty() {
                                        Some("No results found".to_string())
                                    } else {
                                        Some(format!("Found {} results", results.len()))
                                    };
                                    tracker
                                        .record_tool_call("search_code", query, key_findings)
                                        .await?;
                                }
                            }

                            self.format_search_results(&results)
                        }
                        "get_file" => {
                            let path = args
                                .get("path")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default();

                            tracing::debug!("Debug get_file: \"{}\"", path);

                            let result = match self.search_engine.get_file(path, None, None).await {
                                Ok(file_content) => {
                                    if !related_files.contains(&path.to_string()) {
                                        related_files.push(path.to_string());
                                    }
                                    format!("File: {}\n\n{}", path, file_content.content)
                                }
                                Err(e) => format!("Error reading file: {}", e),
                            };

                            // Record tool call in processing
                            if let Some(ref processing) = self.processing {
                                let mut tracker = processing.lock().await;
                                if tracker.is_enabled() {
                                    let key_findings = if result.starts_with("Error") {
                                        Some("Failed to read file".to_string())
                                    } else {
                                        Some(format!("Read {} bytes", result.len()))
                                    };
                                    tracker
                                        .record_tool_call("get_file", path, key_findings)
                                        .await?;
                                }
                            }

                            result
                        }
                        _ => "Unknown tool".to_string(),
                    };

                    // Add assistant message with tool call
                    messages.push(
                        ChatCompletionRequestAssistantMessageArgs::default()
                            .tool_calls(vec![tool_call.clone()])
                            .build()?
                            .into(),
                    );

                    // Add tool result message
                    messages.push(ChatCompletionRequestMessage::Tool(
                        async_openai::types::ChatCompletionRequestToolMessageArgs::default()
                            .tool_call_id(tool_call.id)
                            .content(result)
                            .build()?,
                    ));
                }
                iterations += 1;
            } else {
                // Model finished, parse the structured response
                let answer = choice
                    .message
                    .content
                    .unwrap_or_else(|| "Unable to analyze the issue.".to_string());

                // Complete processing
                if let Some(ref processing) = self.processing {
                    let mut tracker = processing.lock().await;
                    if tracker.is_enabled() {
                        tracker.complete_task("2").await?;
                        tracker.complete_task("3").await?;
                        tracker.start_task("4").await?;
                        let summary = format!(
                            "Debug analysis complete.\n\n- Iterations: {}\n- Files examined: {}\n- Code references: {}",
                            iterations + 1,
                            related_files.len(),
                            all_references.len()
                        );
                        tracker.complete_task("4").await?;
                        tracker.complete(summary).await?;
                    }
                }

                return self.parse_analysis_response(
                    &answer,
                    all_references,
                    related_files,
                    parsed_error,
                );
            }
        }

        // Mark search task as complete before synthesis
        if let Some(ref processing) = self.processing {
            let mut tracker = processing.lock().await;
            if tracker.is_enabled() {
                tracker.complete_task("2").await?;
                tracker.start_task("3").await?;
            }
        }

        // If we hit max iterations, ask for final analysis
        messages.push(
            ChatCompletionRequestUserMessageArgs::default()
                .content(
                    "Based on your investigation, please provide your final analysis now with:\n\
                     1. A one-line summary\n\
                     2. Likely causes (ranked by confidence)\n\
                     3. Investigation steps",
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
            .unwrap_or_else(|| "Unable to analyze the issue.".to_string());

        // Complete processing
        if let Some(ref processing) = self.processing {
            let mut tracker = processing.lock().await;
            if tracker.is_enabled() {
                tracker.complete_task("3").await?;
                tracker.start_task("4").await?;
                let summary = format!(
                    "Debug analysis complete (max iterations reached).\n\n- Iterations: {}\n- Files examined: {}\n- Code references: {}",
                    iterations,
                    related_files.len(),
                    all_references.len()
                );
                tracker.complete_task("4").await?;
                tracker.complete(summary).await?;
            }
        }

        self.parse_analysis_response(&answer, all_references, related_files, parsed_error)
    }

    /// Analyze an issue with streaming output for the final synthesis
    pub async fn analyze_streaming(
        &self,
        description: &str,
        error_text: Option<&str>,
        writer: &mut dyn Write,
    ) -> Result<DebugAnalysis> {
        self.analyze_streaming_with_session(description, error_text, None, writer)
            .await
    }

    /// Analyze an issue with streaming output and optional session context
    pub async fn analyze_streaming_with_session(
        &self,
        description: &str,
        error_text: Option<&str>,
        session_context: Option<&str>,
        writer: &mut dyn Write,
    ) -> Result<DebugAnalysis> {
        let input_to_parse = error_text.unwrap_or(description);
        let parsed_error = self.error_parser.parse(input_to_parse);

        let user_message = self.build_user_message_with_session(
            description,
            error_text,
            &parsed_error,
            session_context,
        );

        let mut messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(DEBUG_SYSTEM_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(user_message)
                .build()?
                .into(),
        ];

        let tools = vec![self.create_search_tool()?, self.create_get_file_tool()?];
        let mut all_references: Vec<CodeReference> = Vec::new();
        let mut related_files: Vec<String> = Vec::new();
        let mut iterations = 0;

        // Agentic loop: let the LLM search and analyze (tool calls are not streamed)
        loop {
            if iterations >= self.config.max_iterations {
                tracing::debug!(
                    "Reached maximum iterations ({}), synthesizing answer with streaming",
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

                            tracing::debug!("Debug search: \"{}\"", query);

                            let mut context = QueryContext::for_debug();
                            context.query_type = classify_query_type(query);
                            let results = self
                                .search_engine
                                .search_with_context(&self.index_name, query, limit, &context)
                                .await?;

                            for result in &results {
                                all_references.push(CodeReference::from_search_result(
                                    result.file_path.clone(),
                                    result.start_line,
                                    result.end_line,
                                    result.content.clone(),
                                    result.language.clone(),
                                ));
                                if !related_files.contains(&result.file_path) {
                                    related_files.push(result.file_path.clone());
                                }
                            }

                            self.format_search_results(&results)
                        }
                        "get_file" => {
                            let path = args
                                .get("path")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default();

                            tracing::debug!("Debug get_file: \"{}\"", path);

                            match self.search_engine.get_file(path, None, None).await {
                                Ok(file_content) => {
                                    if !related_files.contains(&path.to_string()) {
                                        related_files.push(path.to_string());
                                    }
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
                // Model finished - stream the final response
                let answer = choice
                    .message
                    .content
                    .unwrap_or_else(|| "Unable to analyze the issue.".to_string());

                // Print the answer to writer
                let _ = writer.write_all(answer.as_bytes());
                let _ = writer.flush();

                return self.parse_analysis_response(
                    &answer,
                    all_references,
                    related_files,
                    parsed_error,
                );
            }
        }

        // If we hit max iterations, stream the final analysis
        messages.push(
            ChatCompletionRequestUserMessageArgs::default()
                .content(
                    "Based on your investigation, please provide your final analysis now with:\n\
                     1. A one-line summary\n\
                     2. Likely causes (ranked by confidence)\n\
                     3. Investigation steps",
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
            full_answer = "Unable to analyze the issue.".to_string();
        }

        self.parse_analysis_response(&full_answer, all_references, related_files, parsed_error)
    }

    #[allow(dead_code)]
    fn build_user_message(
        &self,
        description: &str,
        error_text: Option<&str>,
        parsed: &ParsedError,
    ) -> String {
        self.build_user_message_with_session(description, error_text, parsed, None)
    }

    fn build_user_message_with_session(
        &self,
        description: &str,
        error_text: Option<&str>,
        parsed: &ParsedError,
        session_context: Option<&str>,
    ) -> String {
        let mut msg = String::new();

        // Include session context at the top if provided
        if let Some(session_ctx) = session_context {
            msg.push_str("## Session Context\n");
            msg.push_str("The following is context from the current debugging session. Use it to understand what has already been investigated, what was tried, and what failed. Avoid repeating failed approaches.\n\n");
            msg.push_str(session_ctx);
            msg.push_str("\n\n---\n\n");
        }

        msg.push_str("## Issue Description\n");
        msg.push_str(description);
        msg.push_str("\n\n");

        if let Some(error) = error_text {
            msg.push_str("## Error/Stack Trace\n```\n");
            msg.push_str(error);
            msg.push_str("\n```\n\n");
        }

        // Add parsed error context
        msg.push_str("## Parsed Error Context\n");
        msg.push_str(&format!("- Error Type: {:?}\n", parsed.error_type));

        if !parsed.message.is_empty() {
            msg.push_str(&format!("- Message: {}\n", parsed.message));
        }

        if let Some(ref code) = parsed.error_code {
            msg.push_str(&format!("- Error Code: {}\n", code));
        }

        if !parsed.locations.is_empty() {
            msg.push_str("- Locations:\n");
            for loc in &parsed.locations {
                let line_info = loc.line.map(|l| format!(":{}", l)).unwrap_or_default();
                let col_info = loc.column.map(|c| format!(":{}", c)).unwrap_or_default();
                msg.push_str(&format!("  - {}{}{}\n", loc.file_path, line_info, col_info));
            }
        }

        if !parsed.functions.is_empty() {
            msg.push_str(&format!("- Functions: {}\n", parsed.functions.join(", ")));
        }

        msg.push_str("\nPlease search the codebase and analyze the root cause of this issue.");
        msg
    }

    fn create_search_tool(&self) -> Result<ChatCompletionTool> {
        let function = FunctionObjectArgs::default()
            .name("search_code")
            .description(
                "Search the indexed codebase using semantic similarity. \
                 Returns relevant code chunks with file paths and line numbers.",
            )
            .parameters(json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "The search query - describe what you're looking for"
                    },
                    "limit": {
                        "type": "number",
                        "description": "Maximum number of results to return (default: 5)"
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

    fn parse_analysis_response(
        &self,
        response: &str,
        references: Vec<CodeReference>,
        related_files: Vec<String>,
        parsed_error: ParsedError,
    ) -> Result<DebugAnalysis> {
        // Extract summary (first sentence or line that looks like a summary)
        let summary = self.extract_summary(response);

        // Extract likely causes
        let likely_causes = self.extract_likely_causes(response);

        // Extract investigation steps
        let investigation_steps = self.extract_investigation_steps(response);

        // Deduplicate references
        let mut seen = std::collections::HashSet::new();
        let relevant_code: Vec<CodeReference> = references
            .into_iter()
            .filter(|r| {
                let key = format!("{}:{}", r.file_path, r.start_line);
                seen.insert(key)
            })
            .collect();

        Ok(DebugAnalysis {
            summary,
            likely_causes,
            relevant_code,
            investigation_steps,
            related_files,
            parsed_error,
        })
    }

    fn extract_summary(&self, response: &str) -> String {
        // Look for a summary section or extract the first meaningful sentence
        let lines: Vec<&str> = response.lines().collect();

        for line in &lines {
            let trimmed = line.trim();
            // Skip headers and empty lines
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            // Look for summary markers
            if trimmed.to_lowercase().starts_with("summary:") {
                return trimmed
                    .strip_prefix("summary:")
                    .or_else(|| trimmed.strip_prefix("Summary:"))
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|| trimmed.to_string());
            }
            // Take first non-header line as summary if no marker found
            if !trimmed.starts_with('-') && !trimmed.starts_with('*') && !trimmed.starts_with("1.")
            {
                return trimmed.to_string();
            }
        }

        "Unable to determine root cause from available information.".to_string()
    }

    fn extract_likely_causes(&self, response: &str) -> Vec<LikelyCause> {
        let mut causes = Vec::new();
        let mut in_causes_section = false;
        let mut current_cause: Option<(String, Vec<String>)> = None;

        for line in response.lines() {
            let trimmed = line.trim();

            // Detect causes section
            if trimmed.to_lowercase().contains("likely cause")
                || trimmed.to_lowercase().contains("root cause")
                || trimmed.to_lowercase().contains("potential cause")
            {
                in_causes_section = true;
                continue;
            }

            // Detect end of causes section
            if in_causes_section
                && (trimmed.to_lowercase().starts_with("investigation")
                    || trimmed.to_lowercase().starts_with("next step")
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
                // Look for numbered or bulleted items
                if trimmed.starts_with('-')
                    || trimmed.starts_with('*')
                    || trimmed
                        .chars()
                        .next()
                        .map(|c| c.is_ascii_digit())
                        .unwrap_or(false)
                {
                    // Save previous cause if any
                    if let Some((desc, evidence)) = current_cause.take() {
                        causes.push(LikelyCause {
                            description: desc,
                            confidence: 1.0 - (causes.len() as f32 * 0.15).min(0.6),
                            evidence,
                        });
                    }
                    // Start new cause
                    let desc = trimmed
                        .trim_start_matches(|c: char| {
                            c == '-' || c == '*' || c.is_ascii_digit() || c == '.' || c == ')'
                        })
                        .trim()
                        .to_string();
                    current_cause = Some((desc, Vec::new()));
                } else if !trimmed.is_empty() {
                    // Add as evidence to current cause
                    if let Some((_, ref mut evidence)) = current_cause {
                        evidence.push(trimmed.to_string());
                    }
                }
            }
        }

        // Don't forget the last cause
        if let Some((desc, evidence)) = current_cause.take() {
            causes.push(LikelyCause {
                description: desc,
                confidence: 1.0 - (causes.len() as f32 * 0.15).min(0.6),
                evidence,
            });
        }

        // If no structured causes found, create one from the response
        if causes.is_empty() {
            causes.push(LikelyCause {
                description: "See analysis above for details".to_string(),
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

            // Detect investigation section
            if trimmed.to_lowercase().contains("investigation step")
                || trimmed.to_lowercase().contains("next step")
                || trimmed.to_lowercase().contains("debugging step")
                || trimmed.to_lowercase().contains("recommended step")
            {
                in_steps_section = true;
                continue;
            }

            if in_steps_section {
                // Look for numbered items
                if trimmed
                    .chars()
                    .next()
                    .map(|c| c.is_ascii_digit())
                    .unwrap_or(false)
                    || trimmed.starts_with('-')
                    || trimmed.starts_with('*')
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
        }

        // If no structured steps found, provide defaults based on parsed error
        if steps.is_empty() {
            steps.push(InvestigationStep {
                step: 1,
                action: "Review the code references above for the error location".to_string(),
                rationale: "Understanding the immediate error context".to_string(),
            });
            steps.push(InvestigationStep {
                step: 2,
                action: "Trace the data flow to understand how the error state was reached"
                    .to_string(),
                rationale: "Finding the root cause often requires tracing backwards".to_string(),
            });
            steps.push(InvestigationStep {
                step: 3,
                action: "Add logging or breakpoints to verify the hypothesis".to_string(),
                rationale: "Confirming the root cause before implementing a fix".to_string(),
            });
        }

        steps
    }
}
