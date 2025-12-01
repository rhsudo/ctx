use anyhow::{Context, Result};
use async_openai::{
    config::OpenAIConfig,
    types::{
        ChatCompletionRequestMessage, ChatCompletionRequestSystemMessageArgs,
        ChatCompletionRequestUserMessageArgs, ChatCompletionRequestAssistantMessageArgs,
        ChatCompletionTool, ChatCompletionToolArgs, ChatCompletionToolType,
        CreateChatCompletionRequestArgs, FunctionObjectArgs,
    },
    Client,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

use crate::config::ChatConfig;
use crate::search::{QueryContext, SearchEngine, SearchResult};

/// Response from ask_codebase query
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryResponse {
    /// The synthesized answer to the question
    pub answer: String,
    /// Explanation of search strategy and reasoning
    pub reasoning: String,
    /// Code references that support the answer
    pub references: Vec<CodeReference>,
}

/// A code reference supporting an answer
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeReference {
    pub file_path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

impl From<SearchResult> for CodeReference {
    fn from(result: SearchResult) -> Self {
        Self {
            file_path: result.file_path,
            start_line: result.start_line,
            end_line: result.end_line,
            content: result.content,
            language: result.language,
        }
    }
}

const SYSTEM_PROMPT: &str = r#"You are a code analysis assistant that answers questions about a codebase.

Your task is to:
1. Search the codebase to find relevant code
2. Analyze the search results
3. Synthesize a clear, accurate answer

You have access to a `search_code` tool that performs semantic search over the indexed codebase.

Guidelines:
- Start by searching for the most relevant terms from the question
- If initial results aren't sufficient, refine your search with different queries
- Focus on understanding the code structure, patterns, and relationships
- Provide specific file paths and line numbers when referencing code
- Be concise but thorough in your explanations
- If you cannot find enough information to answer, say so clearly

When you have gathered enough information, provide your final answer."#;

/// Engine for answering questions about a codebase using LLM + search
pub struct QueryEngine {
    client: Client<OpenAIConfig>,
    config: ChatConfig,
    search_engine: Arc<SearchEngine>,
    index_name: String,
}

impl QueryEngine {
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
        })
    }

    /// Answer a question about the codebase
    pub async fn query(&self, question: &str) -> Result<QueryResponse> {
        let mut messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(SYSTEM_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(format!(
                    "Question: {}\n\nPlease search the codebase and provide a comprehensive answer.",
                    question
                ))
                .build()?
                .into(),
        ];

        let tools = vec![self.create_search_tool()?];
        let mut all_references: Vec<CodeReference> = Vec::new();
        let mut reasoning_steps: Vec<String> = Vec::new();
        let mut iterations = 0;

        loop {
            if iterations >= self.config.max_iterations {
                reasoning_steps.push(format!(
                    "Reached maximum iterations ({}), synthesizing answer from gathered context.",
                    self.config.max_iterations
                ));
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

            // Check if the model wants to call a tool
            if let Some(tool_calls) = choice.message.tool_calls {
                for tool_call in tool_calls {
                    if tool_call.function.name == "search_code" {
                        let args: Value = serde_json::from_str(&tool_call.function.arguments)
                            .unwrap_or_default();
                        let query = args
                            .get("query")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default();
                        let limit = args
                            .get("limit")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(5) as usize;

                        reasoning_steps.push(format!("Searching for: \"{}\"", query));

                        // Execute the search with ask_codebase context
                        let context = QueryContext::for_ask_codebase();
                        let results = self
                            .search_engine
                            .search_with_context(&self.index_name, query, limit, &context)
                            .await?;

                        // Collect references
                        for result in &results {
                            all_references.push(CodeReference::from(result.clone()));
                        }

                        // Format results for the LLM
                        let formatted_results = self.format_search_results(&results);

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
                                .content(formatted_results)
                                .build()?
                        ));
                    }
                }
                iterations += 1;
            } else {
                // Model finished, extract the answer
                let answer = choice
                    .message
                    .content
                    .unwrap_or_else(|| "Unable to generate answer.".to_string());

                // Deduplicate references by file_path + start_line
                let mut seen = std::collections::HashSet::new();
                all_references.retain(|r| {
                    let key = format!("{}:{}", r.file_path, r.start_line);
                    seen.insert(key)
                });

                return Ok(QueryResponse {
                    answer,
                    reasoning: reasoning_steps.join("\n"),
                    references: all_references,
                });
            }
        }

        // If we hit max iterations, ask for final answer
        messages.push(
            ChatCompletionRequestUserMessageArgs::default()
                .content("Based on the search results above, please provide your final answer now.")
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
            .unwrap_or_else(|| "Unable to generate answer.".to_string());

        // Deduplicate references
        let mut seen = std::collections::HashSet::new();
        all_references.retain(|r| {
            let key = format!("{}:{}", r.file_path, r.start_line);
            seen.insert(key)
        });

        Ok(QueryResponse {
            answer,
            reasoning: reasoning_steps.join("\n"),
            references: all_references,
        })
    }

    fn create_search_tool(&self) -> Result<ChatCompletionTool> {
        let function = FunctionObjectArgs::default()
            .name("search_code")
            .description("Search the indexed codebase using semantic similarity. Returns relevant code chunks with file paths and line numbers.")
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
}

