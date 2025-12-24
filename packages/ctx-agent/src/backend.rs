//! Backend implementations for AI agent
//!
//! This module provides the AgentBackend trait and implementations
//! for different LLM providers (currently OpenAI-compatible APIs).

use anyhow::Result;
use async_openai::{
    config::OpenAIConfig,
    types::{
        ChatCompletionMessageToolCall, ChatCompletionRequestAssistantMessageArgs,
        ChatCompletionRequestMessage, ChatCompletionRequestSystemMessageArgs,
        ChatCompletionRequestToolMessageArgs, ChatCompletionRequestUserMessageArgs,
        ChatCompletionTool, ChatCompletionToolType, CreateChatCompletionRequestArgs, FunctionObject,
    },
    Client,
};
use async_trait::async_trait;
use serde_json::Value;

use crate::config::AgentConfig;

/// Response from the agent backend
#[derive(Debug, Clone)]
pub enum AgentResponse {
    /// Agent wants to call tools
    ToolCalls(Vec<ToolCall>),
    /// Agent has finished with a final response
    FinalResponse(String),
}

/// A tool call requested by the agent
#[derive(Debug, Clone)]
pub struct ToolCall {
    /// Unique ID for this tool call (used in response)
    pub id: String,
    /// Name of the tool to call
    pub name: String,
    /// Arguments as JSON
    pub arguments: Value,
}

/// Trait for agent backends (LLM providers)
#[async_trait]
pub trait AgentBackend: Send + Sync {
    /// Send a conversation and get a response
    async fn chat(&self, messages: &[Message], tools: &[ToolDefinition]) -> Result<AgentResponse>;
}

/// A message in the conversation
#[derive(Debug, Clone)]
pub enum Message {
    System(String),
    User(String),
    Assistant(String),
    AssistantToolCalls(Vec<ToolCall>),
    Tool { tool_call_id: String, content: String },
}

/// Tool definition for the agent
#[derive(Debug, Clone)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// OpenAI-compatible backend implementation
pub struct OpenAIBackend {
    client: Client<OpenAIConfig>,
    model: String,
}

impl OpenAIBackend {
    /// Create a new OpenAI backend
    pub fn new(config: &AgentConfig) -> Result<Self> {
        let mut openai_config = OpenAIConfig::new();

        // Set API key from config or environment
        if let Some(ref key) = config.api_key {
            openai_config = openai_config.with_api_key(key);
        }

        // Set custom base URL if provided
        if let Some(ref base_url) = config.base_url {
            openai_config = openai_config.with_api_base(base_url);
        }

        let client = Client::with_config(openai_config);

        Ok(Self {
            client,
            model: config.model.clone(),
        })
    }

    /// Convert our messages to OpenAI format
    fn convert_messages(
        &self,
        messages: &[Message],
    ) -> Result<Vec<ChatCompletionRequestMessage>> {
        let mut result = Vec::new();

        for msg in messages {
            match msg {
                Message::System(content) => {
                    result.push(
                        ChatCompletionRequestSystemMessageArgs::default()
                            .content(content.clone())
                            .build()?
                            .into(),
                    );
                }
                Message::User(content) => {
                    result.push(
                        ChatCompletionRequestUserMessageArgs::default()
                            .content(content.clone())
                            .build()?
                            .into(),
                    );
                }
                Message::Assistant(content) => {
                    result.push(
                        ChatCompletionRequestAssistantMessageArgs::default()
                            .content(content.clone())
                            .build()?
                            .into(),
                    );
                }
                Message::AssistantToolCalls(tool_calls) => {
                    let openai_tool_calls: Vec<ChatCompletionMessageToolCall> = tool_calls
                        .iter()
                        .map(|tc| ChatCompletionMessageToolCall {
                            id: tc.id.clone(),
                            r#type: ChatCompletionToolType::Function,
                            function: async_openai::types::FunctionCall {
                                name: tc.name.clone(),
                                arguments: tc.arguments.to_string(),
                            },
                        })
                        .collect();

                    result.push(
                        ChatCompletionRequestAssistantMessageArgs::default()
                            .tool_calls(openai_tool_calls)
                            .build()?
                            .into(),
                    );
                }
                Message::Tool {
                    tool_call_id,
                    content,
                } => {
                    result.push(
                        ChatCompletionRequestToolMessageArgs::default()
                            .tool_call_id(tool_call_id.clone())
                            .content(content.clone())
                            .build()?
                            .into(),
                    );
                }
            }
        }

        Ok(result)
    }

    /// Convert our tool definitions to OpenAI format
    fn convert_tools(&self, tools: &[ToolDefinition]) -> Vec<ChatCompletionTool> {
        tools
            .iter()
            .map(|tool| ChatCompletionTool {
                r#type: ChatCompletionToolType::Function,
                function: FunctionObject {
                    name: tool.name.clone(),
                    description: Some(tool.description.clone()),
                    parameters: Some(tool.parameters.clone()),
                    strict: None,
                },
            })
            .collect()
    }
}

#[async_trait]
impl AgentBackend for OpenAIBackend {
    async fn chat(&self, messages: &[Message], tools: &[ToolDefinition]) -> Result<AgentResponse> {
        let openai_messages = self.convert_messages(messages)?;
        let openai_tools = self.convert_tools(tools);

        let mut request_builder = CreateChatCompletionRequestArgs::default();
        request_builder.model(&self.model).messages(openai_messages);

        // Only add tools if we have any
        if !openai_tools.is_empty() {
            request_builder.tools(openai_tools);
        }

        let request = request_builder.build()?;

        let response = self.client.chat().create(request).await?;

        // Get the first choice
        let choice = response
            .choices
            .first()
            .ok_or_else(|| anyhow::anyhow!("No response from model"))?;

        // Check if there are tool calls
        if let Some(ref tool_calls) = choice.message.tool_calls {
            if !tool_calls.is_empty() {
                let calls: Vec<ToolCall> = tool_calls
                    .iter()
                    .map(|tc| {
                        let arguments: Value =
                            serde_json::from_str(&tc.function.arguments).unwrap_or(Value::Null);
                        ToolCall {
                            id: tc.id.clone(),
                            name: tc.function.name.clone(),
                            arguments,
                        }
                    })
                    .collect();
                return Ok(AgentResponse::ToolCalls(calls));
            }
        }

        // Otherwise it's a final response
        let content = choice
            .message
            .content
            .clone()
            .unwrap_or_default();

        Ok(AgentResponse::FinalResponse(content))
    }
}
