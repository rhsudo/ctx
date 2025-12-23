//! ctx-ai-mcp: MCP server for AI/RAG operations
//!
//! This binary provides AI-powered MCP tools as a standalone server.
//!
//! # Usage
//!
//! ```bash
//! # Start with stdio transport (default)
//! ctx-ai-mcp
//!
//! # Start with SSE transport
//! ctx-ai-mcp --sse --host 127.0.0.1 --port 8082
//!
//! # Specify index
//! ctx-ai-mcp --index my-project
//! ```

use anyhow::Result;
use clap::Parser;
use rmcp::{
    model::{
        CallToolRequestParam, CallToolResult, Content, Implementation, ListToolsResult,
        PaginatedRequestParam, ServerCapabilities, ServerInfo, Tool, ToolsCapability,
    },
    serve_server,
    service::RequestContext,
    transport::{io::stdio, sse_server::SseServer},
    ErrorData as McpError, RoleServer, ServerHandler,
};
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use std::net::SocketAddr;
use std::sync::Arc;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use ctx_core::config::Config;
use ctx_ai::commands::{self, AskOptions, DebugOptions};

/// MCP server for ctx-ai - AI/RAG tools
#[derive(Parser)]
#[command(name = "ctx-ai-mcp")]
#[command(about = "MCP server for ctx-ai - provides AI/RAG tools for LLM integration")]
#[command(version)]
struct Cli {
    /// Path to configuration file
    #[arg(short, long)]
    config: Option<std::path::PathBuf>,

    /// Enable verbose output
    #[arg(short, long)]
    verbose: bool,

    /// Use stdio transport (default)
    #[arg(long, group = "transport")]
    stdio: bool,

    /// Use SSE transport
    #[arg(long, group = "transport")]
    sse: bool,

    /// Host address for SSE server
    #[arg(long, default_value = "127.0.0.1")]
    host: String,

    /// Port for SSE server
    #[arg(long, default_value = "8082")]
    port: u16,

    /// Index name (defaults to current directory)
    #[arg(short, long)]
    index: Option<String>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    // Initialize logging
    let filter = if cli.verbose {
        EnvFilter::new("debug")
    } else {
        EnvFilter::new("info")
    };

    tracing_subscriber::registry()
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(false)
                .with_writer(std::io::stderr),
        )
        .init();

    // Load configuration
    let config = Config::load(cli.config.as_deref())?;

    // Determine default index from current directory
    let index_name = cli.index.or_else(|| {
        std::env::current_dir()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
    });

    // Start server
    if cli.sse {
        tracing::info!(
            "Starting ctx-ai-mcp with SSE transport on {}:{}",
            cli.host,
            cli.port
        );
        serve_sse(&cli.host, cli.port, config, index_name).await?;
    } else {
        tracing::info!("Starting ctx-ai-mcp with stdio transport");
        serve_stdio(config, index_name).await?;
    }

    Ok(())
}

async fn serve_stdio(config: Config, index_name: Option<String>) -> Result<()> {
    let handler = AiMcpHandler::new(config, index_name).await?;
    let transport = stdio();
    let server = serve_server(handler, transport).await?;
    server.waiting().await?;
    Ok(())
}

async fn serve_sse(host: &str, port: u16, config: Config, index_name: Option<String>) -> Result<()> {
    let addr: SocketAddr = format!("{}:{}", host, port).parse()?;
    let sse_server = SseServer::serve(addr).await?;

    let ct = sse_server.with_service(move || {
        let config = config.clone();
        let index_name = index_name.clone();
        futures::executor::block_on(async {
            AiMcpHandler::new(config, index_name).await.unwrap()
        })
    });

    ct.cancelled().await;
    Ok(())
}

/// Helper to convert JSON to Map for schema
fn create_schema(schema: Value) -> Map<String, Value> {
    schema.as_object().cloned().unwrap_or_default()
}

/// Handler for AI-related MCP requests
#[derive(Clone)]
struct AiMcpHandler {
    #[allow(dead_code)]
    config: Config,
    index_name: Option<String>,
}

impl AiMcpHandler {
    async fn new(config: Config, index_name: Option<String>) -> Result<Self> {
        Ok(Self { config, index_name })
    }

    fn get_index_name(&self, args: &Value) -> String {
        args.get("index")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .or_else(|| self.index_name.clone())
            .unwrap_or_else(|| "default".to_string())
    }

    fn create_tools() -> Vec<Tool> {
        vec![
            Tool {
                name: Cow::Borrowed("ask_codebase"),
                title: Some("Ask Codebase".to_string()),
                description: Some(Cow::Borrowed(
                    "Ask a question about the codebase and get an AI-generated answer using RAG",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "question": {
                            "type": "string",
                            "description": "The question to ask about the codebase"
                        },
                        "index": {
                            "type": "string",
                            "description": "Index name to search"
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Maximum code chunks to retrieve (default 10)"
                        },
                        "hyde": {
                            "type": "boolean",
                            "description": "Enable HyDE for better retrieval"
                        },
                        "expand": {
                            "type": "boolean",
                            "description": "Enable sub-question expansion"
                        }
                    },
                    "required": ["question"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("debug_issue"),
                title: Some("Debug Issue".to_string()),
                description: Some(Cow::Borrowed(
                    "Debug an issue by analyzing error messages, stack traces, or symptom descriptions",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "description": {
                            "type": "string",
                            "description": "Description of the issue or symptom"
                        },
                        "error_text": {
                            "type": "string",
                            "description": "Error message or stack trace to analyze"
                        },
                        "index": {
                            "type": "string",
                            "description": "Index name to search"
                        }
                    },
                    "required": ["description"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("analyze_logs"),
                title: Some("Analyze Logs".to_string()),
                description: Some(Cow::Borrowed(
                    "Analyze log content to identify root causes and error patterns",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "log_content": {
                            "type": "string",
                            "description": "Log content to analyze"
                        },
                        "indexes": {
                            "type": "array",
                            "items": {"type": "string"},
                            "description": "Index names to search for related code"
                        }
                    },
                    "required": ["log_content"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("get_session_summary"),
                title: Some("Get Session Summary".to_string()),
                description: Some(Cow::Borrowed(
                    "Get a summary of a debugging or analysis session",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "session_id": {
                            "type": "string",
                            "description": "Session ID to summarize"
                        }
                    },
                    "required": ["session_id"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("record_attempt"),
                title: Some("Record Attempt".to_string()),
                description: Some(Cow::Borrowed(
                    "Record a debugging attempt for session tracking",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "session_id": {
                            "type": "string",
                            "description": "Session ID"
                        },
                        "description": {
                            "type": "string",
                            "description": "Description of the attempt"
                        },
                        "success": {
                            "type": "boolean",
                            "description": "Whether the attempt was successful"
                        }
                    },
                    "required": ["session_id", "description", "success"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
        ]
    }

    async fn handle_ask_codebase(&self, args: &Value) -> Result<Value, McpError> {
        let question = args
            .get("question")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("question is required", None))?;

        let index_name = self.get_index_name(args);
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;
        let hyde = args.get("hyde").and_then(|v| v.as_bool()).unwrap_or(false);
        let expand = args.get("expand").and_then(|v| v.as_bool()).unwrap_or(false);

        let options = AskOptions {
            hyde,
            expand,
            limit,
            ..Default::default()
        };

        let answer = commands::ask_codebase(question, &index_name, options)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "answer": answer.answer,
            "context": answer.context.iter().map(|c| json!({
                "file_path": c.file_path,
                "start_line": c.start_line,
                "end_line": c.end_line,
                "content": c.content,
                "score": c.score
            })).collect::<Vec<_>>(),
            "sub_questions": answer.sub_questions,
            "used_hyde": answer.used_hyde
        }))
    }

    async fn handle_debug_issue(&self, args: &Value) -> Result<Value, McpError> {
        let description = args
            .get("description")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("description is required", None))?;

        let error_text = args.get("error_text").and_then(|v| v.as_str());
        let index_name = self.get_index_name(args);

        let options = DebugOptions::default();

        let analysis = commands::debug_issue(description, error_text, &index_name, options)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "summary": analysis.summary,
            "likely_causes": analysis.likely_causes.iter().map(|c| json!({
                "description": c.description,
                "confidence": c.confidence,
                "evidence": c.evidence
            })).collect::<Vec<_>>(),
            "investigation_steps": analysis.investigation_steps.iter().map(|s| json!({
                "step": s.step,
                "action": s.action,
                "rationale": s.rationale
            })).collect::<Vec<_>>(),
            "relevant_code": analysis.relevant_code.iter().map(|c| json!({
                "file_path": c.file_path,
                "start_line": c.start_line,
                "end_line": c.end_line
            })).collect::<Vec<_>>(),
            "related_files": analysis.related_files
        }))
    }

    async fn handle_analyze_logs(&self, args: &Value) -> Result<Value, McpError> {
        let log_content = args
            .get("log_content")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("log_content is required", None))?;

        let indexes = args
            .get("indexes")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            });

        let options = commands::AnalyzeOptions {
            indexes,
            ..Default::default()
        };

        let result = commands::analyze_logs(log_content, options)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "summary": result.summary,
            "error_patterns": result.error_patterns,
            "code_references": result.code_references.iter().map(|r| json!({
                "file_path": r.file_path,
                "line": r.line,
                "relevance": r.relevance
            })).collect::<Vec<_>>(),
            "suggested_actions": result.suggested_actions
        }))
    }

    async fn handle_get_session_summary(&self, args: &Value) -> Result<Value, McpError> {
        let session_id = args
            .get("session_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("session_id is required", None))?;

        let summary = commands::get_session_summary(session_id)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "session_id": session_id,
            "summary": summary
        }))
    }

    async fn handle_record_attempt(&self, args: &Value) -> Result<Value, McpError> {
        let session_id = args
            .get("session_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("session_id is required", None))?;

        let description = args
            .get("description")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("description is required", None))?;

        let success = args
            .get("success")
            .and_then(|v| v.as_bool())
            .ok_or_else(|| McpError::invalid_params("success is required", None))?;

        commands::record_attempt(session_id, description, success)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "recorded": true,
            "session_id": session_id
        }))
    }
}

impl ServerHandler for AiMcpHandler {
    fn get_info(&self) -> ServerInfo {
        ServerInfo {
            protocol_version: Default::default(),
            capabilities: ServerCapabilities {
                tools: Some(ToolsCapability {
                    list_changed: Some(false),
                }),
                ..Default::default()
            },
            server_info: Implementation {
                name: "ctx-ai".to_string(),
                title: Some("AI/RAG Tools".to_string()),
                version: env!("CARGO_PKG_VERSION").to_string(),
                icons: None,
                website_url: None,
            },
            instructions: Some(
                "This server provides AI-powered code analysis tools. \
                 Use ask_codebase to ask questions about the code, \
                 debug_issue to analyze errors, and analyze_logs for log analysis."
                    .to_string(),
            ),
        }
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParam>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult {
            tools: Self::create_tools(),
            next_cursor: None,
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParam,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let args = request.arguments.unwrap_or_default();
        let args_value: Value = serde_json::to_value(&args)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let result = match request.name.as_ref() {
            "ask_codebase" => self.handle_ask_codebase(&args_value).await,
            "debug_issue" => self.handle_debug_issue(&args_value).await,
            "analyze_logs" => self.handle_analyze_logs(&args_value).await,
            "get_session_summary" => self.handle_get_session_summary(&args_value).await,
            "record_attempt" => self.handle_record_attempt(&args_value).await,
            _ => Err(McpError::invalid_params(
                format!("Unknown tool: {}", request.name),
                None,
            )),
        };

        match result {
            Ok(value) => Ok(CallToolResult::success(vec![Content::text(
                serde_json::to_string_pretty(&value).unwrap_or_default(),
            )])),
            Err(e) => Ok(CallToolResult::error(vec![Content::text(format!(
                "Error: {}",
                e
            ))])),
        }
    }
}
