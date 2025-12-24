//! Main agent implementation
//!
//! The Agent orchestrates the LLM backend, tool execution, and validation
//! to perform code modifications.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::backend::{AgentBackend, AgentResponse, Message};
use crate::comments::CommentParser;
use crate::config::AgentConfig;
use crate::executor::ToolExecutor;
use crate::processing::{ProcessingPhase, ProcessingTask, ProcessingTracker};
use crate::tools::ToolConverter;
use crate::validator::{ValidationResult, Validator};

/// Result of an agent run
#[derive(Debug)]
pub struct AgentResult {
    /// Whether the agent succeeded
    pub success: bool,
    /// Final response from the agent
    pub response: String,
    /// Number of tool calls made
    pub tool_calls: usize,
    /// Validation result (if validation was run)
    pub validation: Option<ValidationResult>,
    /// Files that were modified
    pub modified_files: Vec<PathBuf>,
}

/// The main AI agent
pub struct Agent<B: AgentBackend> {
    backend: B,
    config: AgentConfig,
    executor: ToolExecutor,
    validator: Validator,
    comment_parser: CommentParser,
    processing: Arc<Mutex<ProcessingTracker>>,
}

impl<B: AgentBackend> Agent<B> {
    /// Create a new agent with the given backend and config
    pub fn new(backend: B, config: AgentConfig) -> Self {
        let root_dir = config
            .root_dir
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());

        let executor = ToolExecutor::new(root_dir.clone());
        let validator = Validator::new(config.clone());
        let comment_parser = CommentParser::new();
        let processing = ProcessingTracker::new(&root_dir, config.processing.clone());

        Self {
            backend,
            config,
            executor,
            validator,
            comment_parser,
            processing: Arc::new(Mutex::new(processing)),
        }
    }

    /// Get access to the processing tracker
    pub fn processing(&self) -> Arc<Mutex<ProcessingTracker>> {
        self.processing.clone()
    }

    /// Run the agent on a file with the given instruction
    pub async fn run_on_file(&self, file_path: &str, instruction: &str) -> Result<AgentResult> {
        let path = Path::new(file_path);

        // Read the file content
        let original_content = tokio::fs::read_to_string(path)
            .await
            .with_context(|| format!("Failed to read file: {}", file_path))?;

        // Build the user message
        let user_message = format!(
            "File: {}\n\nCurrent content:\n```\n{}\n```\n\nInstruction: {}",
            file_path, original_content, instruction
        );

        // Run the agent loop
        self.run_loop(&user_message, false).await
    }

    /// Run the agent on a file with the given instruction, then validate
    pub async fn run_on_file_with_validation(
        &self,
        file_path: &str,
        instruction: &str,
    ) -> Result<AgentResult> {
        let path = Path::new(file_path);

        // Read the original content for potential rollback
        let original_content = tokio::fs::read_to_string(path)
            .await
            .with_context(|| format!("Failed to read file: {}", file_path))?;

        // Run the agent
        let mut result = self.run_on_file(file_path, instruction).await?;

        // Validate if the file was modified
        if result.modified_files.contains(&path.to_path_buf()) {
            let validation = self.validator.validate(path).await?;

            if !validation.success {
                // Rollback the changes
                tracing::warn!(
                    "Validation failed, rolling back changes to {}",
                    file_path
                );
                tokio::fs::write(path, &original_content).await?;
                result.success = false;
            }

            result.validation = Some(validation);
        }

        Ok(result)
    }

    /// Process @ai comments in a file
    pub async fn process_ai_comments(&self, file_path: &str) -> Result<AgentResult> {
        let path = Path::new(file_path);

        // Read the file
        let content = tokio::fs::read_to_string(path)
            .await
            .with_context(|| format!("Failed to read file: {}", file_path))?;

        // Parse @ai comments
        let comments = self.comment_parser.parse_file(&content);

        if comments.is_empty() {
            return Ok(AgentResult {
                success: true,
                response: "No @ai comments found".to_string(),
                tool_calls: 0,
                validation: None,
                modified_files: vec![],
            });
        }

        // Batch instructions
        let instruction = CommentParser::batch_instructions(&comments);

        tracing::info!(
            "Found {} @ai comment(s) in {}",
            comments.len(),
            file_path
        );

        // Run the agent with the batched instruction
        let result = self
            .run_on_file_with_validation(file_path, &instruction)
            .await?;

        // If successful, remove the @ai comments
        if result.success {
            let new_content = tokio::fs::read_to_string(path).await?;
            let cleaned_content = self.comment_parser.remove_comments(&new_content, &comments);

            // Only write if something changed
            if cleaned_content != new_content {
                tokio::fs::write(path, &cleaned_content).await?;
            }
        }

        Ok(result)
    }

    /// Run the agent loop until completion or max iterations
    async fn run_loop(&self, initial_message: &str, _validate: bool) -> Result<AgentResult> {
        self.run_loop_with_prompt(initial_message, &self.config.system_prompt).await
    }

    /// Run the agent loop with a custom system prompt
    async fn run_loop_with_prompt(&self, initial_message: &str, system_prompt: &str) -> Result<AgentResult> {
        let tools = ToolConverter::all_tools();

        // Initialize processing tracking
        {
            let mut processing = self.processing.lock().await;
            if processing.is_enabled() {
                processing.initialize(initial_message).await?;
                processing.set_phase(ProcessingPhase::Planning).await?;
            }
        }

        let mut messages = vec![
            Message::System(system_prompt.to_string()),
            Message::User(initial_message.to_string()),
        ];

        let mut total_tool_calls = 0;
        let mut modified_files = Vec::new();

        for iteration in 0..self.config.max_iterations {
            tracing::debug!("Agent iteration {}/{}", iteration + 1, self.config.max_iterations);

            // Log iteration progress
            {
                let mut processing = self.processing.lock().await;
                if processing.is_enabled() {
                    // Move to execution phase after first iteration
                    if iteration == 1 {
                        processing.set_phase(ProcessingPhase::Execution).await?;
                    }
                    processing
                        .log_progress(format!(
                            "Iteration {}/{}",
                            iteration + 1,
                            self.config.max_iterations
                        ))
                        .await?;
                }
            }

            let response = self.backend.chat(&messages, &tools).await?;

            match response {
                AgentResponse::ToolCalls(tool_calls) => {
                    total_tool_calls += tool_calls.len();

                    // Add assistant message with tool calls
                    messages.push(Message::AssistantToolCalls(tool_calls.clone()));

                    // Execute each tool and add results
                    for tool_call in tool_calls {
                        tracing::debug!("Executing tool: {}", tool_call.name);

                        let result = self
                            .executor
                            .execute(&tool_call.name, &tool_call.arguments)
                            .await;

                        let result_str = match &result {
                            Ok(r) => {
                                // Track file modifications
                                if tool_call.name == "write_file" {
                                    if let Some(path) = tool_call.arguments.get("path").and_then(|v| v.as_str()) {
                                        modified_files.push(PathBuf::from(path));
                                    }
                                }
                                r.clone()
                            }
                            Err(e) => format!("Error: {}", e),
                        };

                        // Record tool call in processing log
                        {
                            let mut processing = self.processing.lock().await;
                            if processing.is_enabled() {
                                // Summarize arguments (handle Value as object or string)
                                let args_summary = if let Some(obj) = tool_call.arguments.as_object() {
                                    obj.iter()
                                        .take(3)
                                        .map(|(k, v)| {
                                            let v_str = v.to_string();
                                            let v_short = if v_str.len() > 50 {
                                                format!("{}...", &v_str[..50])
                                            } else {
                                                v_str
                                            };
                                            format!("{}={}", k, v_short)
                                        })
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                } else {
                                    let s = tool_call.arguments.to_string();
                                    if s.len() > 100 {
                                        format!("{}...", &s[..100])
                                    } else {
                                        s
                                    }
                                };

                                let key_findings = if result.is_ok() {
                                    let r = result_str.clone();
                                    if r.len() > 100 {
                                        Some(format!("{}...", &r[..100]))
                                    } else if !r.is_empty() {
                                        Some(r)
                                    } else {
                                        Some("Success".to_string())
                                    }
                                } else {
                                    Some("Failed".to_string())
                                };

                                processing
                                    .record_tool_call(&tool_call.name, &args_summary, key_findings)
                                    .await?;
                            }
                        }

                        messages.push(Message::Tool {
                            tool_call_id: tool_call.id,
                            content: result_str,
                        });
                    }
                }
                AgentResponse::FinalResponse(response) => {
                    // Complete processing with summary
                    {
                        let mut processing = self.processing.lock().await;
                        if processing.is_enabled() {
                            let summary = format!(
                                "Completed successfully.\n\n- Tool calls: {}\n- Modified files: {}\n\n{}",
                                total_tool_calls,
                                modified_files.len(),
                                if response.len() > 500 {
                                    format!("{}...", &response[..500])
                                } else {
                                    response.clone()
                                }
                            );
                            processing.complete(summary).await?;
                        }
                    }

                    return Ok(AgentResult {
                        success: true,
                        response,
                        tool_calls: total_tool_calls,
                        validation: None,
                        modified_files,
                    });
                }
            }
        }

        // Max iterations reached - update processing
        {
            let mut processing = self.processing.lock().await;
            if processing.is_enabled() {
                processing
                    .set_summary(format!(
                        "Stopped: exceeded maximum iterations ({})",
                        self.config.max_iterations
                    ))
                    .await?;
            }
        }

        // Max iterations reached
        Err(anyhow::anyhow!(
            "Agent exceeded maximum iterations ({})",
            self.config.max_iterations
        ))
    }

    /// Run the agent with explicit task tracking
    pub async fn run_with_tasks(
        &self,
        instruction: &str,
        tasks: Vec<ProcessingTask>,
    ) -> Result<AgentResult> {
        // Initialize processing with tasks
        {
            let mut processing = self.processing.lock().await;
            if processing.is_enabled() {
                processing.initialize(instruction).await?;
                processing.set_tasks(tasks).await?;
                processing.set_phase(ProcessingPhase::Execution).await?;
            }
        }

        self.run_loop(instruction, false).await
    }

    /// Run the agent with just an instruction (autonomous mode)
    ///
    /// The agent will discover and modify files based on the instruction.
    /// No file path is required - the agent uses search tools to find relevant files.
    pub async fn run_script(&self, instruction: &str) -> Result<AgentResult> {
        self.run_script_internal(instruction, false).await
    }

    /// Run the agent with just an instruction, then validate changes
    pub async fn run_script_with_validation(&self, instruction: &str) -> Result<AgentResult> {
        self.run_script_internal(instruction, true).await
    }

    /// Internal implementation for script mode
    async fn run_script_internal(&self, instruction: &str, validate: bool) -> Result<AgentResult> {
        use crate::config::script_system_prompt;

        // Run the agent loop with the script-specific system prompt
        let mut result = self.run_loop_with_prompt(instruction, &script_system_prompt()).await?;

        // Validate modified files if requested
        if validate && !result.modified_files.is_empty() {
            let mut all_valid = true;
            let mut validations = Vec::new();

            for file_path in &result.modified_files {
                let validation = self.validator.validate(file_path).await?;
                if !validation.success {
                    all_valid = false;
                    tracing::warn!(
                        "Validation failed for {}: {}",
                        file_path.display(),
                        validation.summary()
                    );
                }
                validations.push((file_path.clone(), validation));
            }

            if !all_valid {
                result.success = false;
                // Combine validation results into a summary
                if let Some((_, first_validation)) = validations.first() {
                    result.validation = Some(first_validation.clone());
                }
            } else if let Some((_, last_validation)) = validations.last() {
                result.validation = Some(last_validation.clone());
            }
        }

        Ok(result)
    }

    /// Run the agent in dry-run mode (analyze without making changes)
    ///
    /// Returns what changes would be made without actually writing files.
    pub async fn run_script_dry_run(&self, instruction: &str) -> Result<AgentResult> {
        use crate::config::script_system_prompt;

        // For dry-run, we use a modified instruction that asks the agent to analyze
        // and report what changes would be made without actually making them
        let dry_run_instruction = format!(
            "ANALYZE ONLY - DO NOT MAKE CHANGES\n\n\
            Instruction: {}\n\n\
            Analyze what changes would be needed to accomplish this instruction. \
            Use the search and read tools to find relevant files and understand the codebase. \
            Then describe in detail what modifications you would make to each file, \
            but DO NOT call write_file. Report your analysis of planned changes.",
            instruction
        );

        self.run_loop_with_prompt(&dry_run_instruction, &script_system_prompt()).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{AgentBackend, AgentResponse, Message, ToolDefinition};
    use async_trait::async_trait;

    struct MockBackend {
        responses: std::sync::Mutex<Vec<AgentResponse>>,
    }

    impl MockBackend {
        fn new(responses: Vec<AgentResponse>) -> Self {
            Self {
                responses: std::sync::Mutex::new(responses),
            }
        }
    }

    #[async_trait]
    impl AgentBackend for MockBackend {
        async fn chat(
            &self,
            _messages: &[Message],
            _tools: &[ToolDefinition],
        ) -> Result<AgentResponse> {
            let mut responses = self.responses.lock().unwrap();
            if responses.is_empty() {
                Ok(AgentResponse::FinalResponse("Done".to_string()))
            } else {
                Ok(responses.remove(0))
            }
        }
    }

    #[tokio::test]
    async fn test_agent_final_response() {
        let backend = MockBackend::new(vec![AgentResponse::FinalResponse(
            "Changes applied".to_string(),
        )]);
        let config = AgentConfig::default();
        let agent = Agent::new(backend, config);

        let result = agent.run_loop("test", false).await.unwrap();
        assert!(result.success);
        assert_eq!(result.response, "Changes applied");
        assert_eq!(result.tool_calls, 0);
    }

    fn test_config() -> AgentConfig {
        let mut config = AgentConfig::default();
        // Use a temp dir for the test to avoid file creation issues
        let temp_dir = std::env::temp_dir().join("ctx-agent-test");
        let _ = std::fs::create_dir_all(&temp_dir);
        config.root_dir = Some(temp_dir);
        // Disable processing to avoid file I/O in tests
        config.processing.enabled = false;
        config
    }

    #[tokio::test]
    async fn test_run_script_completes_successfully() {
        let backend = MockBackend::new(vec![AgentResponse::FinalResponse(
            "Analyzed codebase and made changes".to_string(),
        )]);
        let config = test_config();
        let agent = Agent::new(backend, config);

        let result = agent.run_script("add logging to all error handlers").await.unwrap();
        assert!(result.success);
        assert!(result.response.contains("Analyzed codebase"));
        assert_eq!(result.tool_calls, 0);
    }

    #[tokio::test]
    async fn test_run_script_dry_run_does_not_modify() {
        let backend = MockBackend::new(vec![AgentResponse::FinalResponse(
            "Would modify 3 files with logging changes".to_string(),
        )]);
        let config = test_config();
        let agent = Agent::new(backend, config);

        let result = agent.run_script_dry_run("add logging everywhere").await.unwrap();
        assert!(result.success);
        assert!(result.modified_files.is_empty(), "dry-run should not modify files");
    }

    #[tokio::test]
    async fn test_run_script_with_validation() {
        let backend = MockBackend::new(vec![AgentResponse::FinalResponse(
            "Applied changes successfully".to_string(),
        )]);
        let config = test_config();
        let agent = Agent::new(backend, config);

        let result = agent.run_script_with_validation("refactor auth module").await.unwrap();
        assert!(result.success);
        // No files modified, so no validation should run
        assert!(result.validation.is_none());
    }
}
