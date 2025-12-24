//! ctx-agent-mcp: MCP server for agent operations
//!
//! This binary provides agent-related MCP tools as a standalone server,
//! including processing workflow tracking.
//!
//! # Usage
//!
//! ```bash
//! # Start with stdio transport (default)
//! ctx-agent-mcp
//!
//! # Start with SSE transport
//! ctx-agent-mcp --sse --host 127.0.0.1 --port 8083
//!
//! # Specify root directory
//! ctx-agent-mcp --root /path/to/project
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
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use ctx_agent::{ProcessingConfig, ProcessingTracker};
use ctx_core::config::Config;

/// MCP server for ctx-agent - agent tools
#[derive(Parser)]
#[command(name = "ctx-agent-mcp")]
#[command(about = "MCP server for ctx-agent - provides agent tools for LLM integration")]
#[command(version)]
struct Cli {
    /// Path to configuration file
    #[arg(short, long)]
    config: Option<PathBuf>,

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
    #[arg(long, default_value = "8083")]
    port: u16,

    /// Root directory for processing (defaults to current directory)
    #[arg(short, long)]
    root: Option<PathBuf>,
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

    // Determine root directory
    let root_dir = cli
        .root
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));

    // Start server
    if cli.sse {
        tracing::info!(
            "Starting ctx-agent-mcp with SSE transport on {}:{}",
            cli.host,
            cli.port
        );
        serve_sse(&cli.host, cli.port, config, root_dir).await?;
    } else {
        tracing::info!("Starting ctx-agent-mcp with stdio transport");
        serve_stdio(config, root_dir).await?;
    }

    Ok(())
}

async fn serve_stdio(config: Config, root_dir: PathBuf) -> Result<()> {
    let handler = AgentMcpHandler::new(config, root_dir)?;
    let transport = stdio();
    let server = serve_server(handler, transport).await?;
    server.waiting().await?;
    Ok(())
}

async fn serve_sse(host: &str, port: u16, config: Config, root_dir: PathBuf) -> Result<()> {
    let addr: SocketAddr = format!("{}:{}", host, port).parse()?;
    let sse_server = SseServer::serve(addr).await?;

    let ct = sse_server.with_service(move || {
        let config = config.clone();
        let root_dir = root_dir.clone();
        AgentMcpHandler::new(config, root_dir).unwrap()
    });

    ct.cancelled().await;
    Ok(())
}

/// Helper to convert JSON to Map for schema
fn create_schema(schema: Value) -> Map<String, Value> {
    schema.as_object().cloned().unwrap_or_default()
}

/// Handler for agent-related MCP requests
#[derive(Clone)]
struct AgentMcpHandler {
    #[allow(dead_code)]
    config: Config,
    tracker: Arc<Mutex<ProcessingTracker>>,
}

impl AgentMcpHandler {
    fn new(config: Config, root_dir: PathBuf) -> Result<Self> {
        // Convert AgentProcessingConfig to ProcessingConfig
        let agent_processing = &config.agent.processing;
        let processing_config = ProcessingConfig {
            enabled: agent_processing.enabled,
            file_path: PathBuf::from(&agent_processing.file_path),
            archive_dir: PathBuf::from(&agent_processing.archive_dir),
            auto_archive: agent_processing.auto_archive,
        };
        let tracker = ProcessingTracker::new(root_dir, processing_config);

        Ok(Self {
            config,
            tracker: Arc::new(Mutex::new(tracker)),
        })
    }

    fn create_tools() -> Vec<Tool> {
        vec![
            Tool {
                name: Cow::Borrowed("get_processing_state"),
                title: Some("Get Processing State".to_string()),
                description: Some(Cow::Borrowed(
                    "Get the current processing workflow state including phase, tasks, and progress",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {},
                    "required": []
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("update_processing_task"),
                title: Some("Update Processing Task".to_string()),
                description: Some(Cow::Borrowed(
                    "Update the status of a processing task (start, complete, or add progress)",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "task_id": {
                            "type": "string",
                            "description": "ID of the task to update"
                        },
                        "action": {
                            "type": "string",
                            "enum": ["start", "complete"],
                            "description": "Action to perform on the task"
                        },
                        "progress_message": {
                            "type": "string",
                            "description": "Optional progress message to log"
                        }
                    },
                    "required": ["task_id", "action"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("archive_processing"),
                title: Some("Archive Processing".to_string()),
                description: Some(Cow::Borrowed(
                    "Archive the current processing file to the .ai/ directory",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "summary": {
                            "type": "string",
                            "description": "Summary of the completed work"
                        }
                    },
                    "required": []
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("initialize_processing"),
                title: Some("Initialize Processing".to_string()),
                description: Some(Cow::Borrowed(
                    "Initialize a new processing workflow with a request description",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "request": {
                            "type": "string",
                            "description": "Description of the processing request"
                        },
                        "tasks": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "id": {"type": "string"},
                                    "content": {"type": "string"},
                                    "active_form": {"type": "string"}
                                },
                                "required": ["id", "content", "active_form"]
                            },
                            "description": "Initial tasks for the workflow"
                        }
                    },
                    "required": ["request"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("log_processing_progress"),
                title: Some("Log Processing Progress".to_string()),
                description: Some(Cow::Borrowed(
                    "Log a progress message to the processing workflow",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "message": {
                            "type": "string",
                            "description": "Progress message to log"
                        }
                    },
                    "required": ["message"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("record_processing_reasoning"),
                title: Some("Record Processing Reasoning".to_string()),
                description: Some(Cow::Borrowed(
                    "Record a reasoning entry (decision, finding, or tool call) to the processing workflow",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "category": {
                            "type": "string",
                            "enum": ["decision", "finding", "tool_call", "approach_change"],
                            "description": "Category of the reasoning entry"
                        },
                        "content": {
                            "type": "string",
                            "description": "Main content of the reasoning"
                        },
                        "context": {
                            "type": "string",
                            "description": "Additional context or rationale"
                        }
                    },
                    "required": ["category", "content"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
        ]
    }

    async fn handle_get_processing_state(&self) -> Result<Value, McpError> {
        let tracker = self.tracker.lock().await;

        if !tracker.is_enabled() {
            return Ok(json!({
                "enabled": false,
                "message": "Processing tracking is disabled"
            }));
        }

        let Some(state) = tracker.state() else {
            return Ok(json!({
                "enabled": true,
                "active": false,
                "message": "No active processing workflow"
            }));
        };

        Ok(json!({
            "enabled": true,
            "active": true,
            "phase": format!("{:?}", state.phase),
            "request": state.request,
            "tasks": state.tasks.iter().map(|t| json!({
                "id": t.id,
                "content": t.content,
                "status": format!("{:?}", t.status),
                "active_form": t.active_form
            })).collect::<Vec<_>>(),
            "progress_log": state.progress_log,
            "reasoning_count": state.reasoning_history.len(),
            "started_at": state.started_at.to_rfc3339()
        }))
    }

    async fn handle_update_processing_task(&self, args: &Value) -> Result<Value, McpError> {
        let task_id = args
            .get("task_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("task_id is required", None))?;

        let action = args
            .get("action")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("action is required", None))?;

        let mut tracker = self.tracker.lock().await;

        if !tracker.is_enabled() {
            return Err(McpError::internal_error(
                "Processing tracking is disabled",
                None,
            ));
        }

        match action {
            "start" => {
                tracker
                    .start_task(task_id)
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            }
            "complete" => {
                tracker
                    .complete_task(task_id)
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            }
            _ => {
                return Err(McpError::invalid_params(
                    format!("Unknown action: {}", action),
                    None,
                ));
            }
        }

        // Log progress message if provided
        if let Some(message) = args.get("progress_message").and_then(|v| v.as_str()) {
            tracker
                .log_progress(message)
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        }

        Ok(json!({
            "success": true,
            "task_id": task_id,
            "action": action
        }))
    }

    async fn handle_archive_processing(&self, args: &Value) -> Result<Value, McpError> {
        let summary = args
            .get("summary")
            .and_then(|v| v.as_str())
            .unwrap_or("Processing complete");

        let mut tracker = self.tracker.lock().await;

        if !tracker.is_enabled() {
            return Err(McpError::internal_error(
                "Processing tracking is disabled",
                None,
            ));
        }

        // Complete the processing
        tracker
            .complete(summary)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        // Archive it
        let archive_path = tracker
            .archive()
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "success": true,
            "archived_to": archive_path.map(|p| p.display().to_string())
        }))
    }

    async fn handle_initialize_processing(&self, args: &Value) -> Result<Value, McpError> {
        let request = args
            .get("request")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("request is required", None))?;

        let mut tracker = self.tracker.lock().await;

        if !tracker.is_enabled() {
            return Err(McpError::internal_error(
                "Processing tracking is disabled",
                None,
            ));
        }

        // Initialize
        tracker
            .initialize(request)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        // Add tasks if provided
        if let Some(tasks_array) = args.get("tasks").and_then(|v| v.as_array()) {
            let tasks: Vec<ctx_agent::ProcessingTask> = tasks_array
                .iter()
                .filter_map(|t| {
                    let id = t.get("id")?.as_str()?;
                    let content = t.get("content")?.as_str()?;
                    let active_form = t.get("active_form")?.as_str()?;
                    Some(ctx_agent::ProcessingTask::new(id, content, active_form))
                })
                .collect();

            if !tasks.is_empty() {
                tracker
                    .set_tasks(tasks)
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            }
        }

        Ok(json!({
            "success": true,
            "request": request
        }))
    }

    async fn handle_log_processing_progress(&self, args: &Value) -> Result<Value, McpError> {
        let message = args
            .get("message")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("message is required", None))?;

        let mut tracker = self.tracker.lock().await;

        if !tracker.is_enabled() {
            return Err(McpError::internal_error(
                "Processing tracking is disabled",
                None,
            ));
        }

        tracker
            .log_progress(message)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "success": true,
            "message": message
        }))
    }

    async fn handle_record_processing_reasoning(&self, args: &Value) -> Result<Value, McpError> {
        let category = args
            .get("category")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("category is required", None))?;

        let content = args
            .get("content")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("content is required", None))?;

        let context = args.get("context").and_then(|v| v.as_str());

        let mut tracker = self.tracker.lock().await;

        if !tracker.is_enabled() {
            return Err(McpError::internal_error(
                "Processing tracking is disabled",
                None,
            ));
        }

        match category {
            "decision" => {
                tracker
                    .record_decision(content, context.map(|s| s.to_string()))
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            }
            "finding" => {
                tracker
                    .record_finding(content, context.map(|s| s.to_string()))
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            }
            "tool_call" => {
                // For tool_call, content is the tool name, context contains args
                tracker
                    .record_tool_call(content, context.unwrap_or(""), None)
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            }
            "approach_change" => {
                tracker
                    .record_approach_change(content, context.map(|s| s.to_string()))
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            }
            _ => {
                return Err(McpError::invalid_params(
                    format!("Unknown category: {}", category),
                    None,
                ));
            }
        }

        Ok(json!({
            "success": true,
            "category": category,
            "content": content
        }))
    }
}

impl ServerHandler for AgentMcpHandler {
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
                name: "ctx-agent".to_string(),
                title: Some("Agent Tools".to_string()),
                version: env!("CARGO_PKG_VERSION").to_string(),
                icons: None,
                website_url: None,
            },
            instructions: Some(
                "This server provides agent workflow tools. \
                 Use get_processing_state to check current workflow status, \
                 update_processing_task to update task progress, and \
                 archive_processing to archive completed workflows."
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
            "get_processing_state" => self.handle_get_processing_state().await,
            "update_processing_task" => self.handle_update_processing_task(&args_value).await,
            "archive_processing" => self.handle_archive_processing(&args_value).await,
            "initialize_processing" => self.handle_initialize_processing(&args_value).await,
            "log_processing_progress" => self.handle_log_processing_progress(&args_value).await,
            "record_processing_reasoning" => {
                self.handle_record_processing_reasoning(&args_value).await
            }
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
