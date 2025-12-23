//! ctx-web-mcp: MCP server for web search and research
//!
//! This binary provides web search and research MCP tools as a standalone server.
//!
//! # Usage
//!
//! ```bash
//! # Start with stdio transport (default)
//! ctx-web-mcp
//!
//! # Start with SSE transport
//! ctx-web-mcp --sse --host 127.0.0.1 --port 8084
//!
//! # Specify index for code context
//! ctx-web-mcp --index my-project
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
use ctx_web::commands;

/// MCP server for ctx-web - web search and research tools
#[derive(Parser)]
#[command(name = "ctx-web-mcp")]
#[command(
    about = "MCP server for ctx-web - provides web search and research tools for LLM integration"
)]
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
    #[arg(long, default_value = "8084")]
    port: u16,

    /// Index name for code context (defaults to current directory)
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
            "Starting ctx-web-mcp with SSE transport on {}:{}",
            cli.host,
            cli.port
        );
        serve_sse(&cli.host, cli.port, config, index_name).await?;
    } else {
        tracing::info!("Starting ctx-web-mcp with stdio transport");
        serve_stdio(config, index_name).await?;
    }

    Ok(())
}

async fn serve_stdio(config: Config, index_name: Option<String>) -> Result<()> {
    let handler = WebMcpHandler::new(config, index_name).await?;
    let transport = stdio();
    let server = serve_server(handler, transport).await?;
    server.waiting().await?;
    Ok(())
}

async fn serve_sse(
    host: &str,
    port: u16,
    config: Config,
    index_name: Option<String>,
) -> Result<()> {
    let addr: SocketAddr = format!("{}:{}", host, port).parse()?;
    let sse_server = SseServer::serve(addr).await?;

    let ct = sse_server.with_service(move || {
        let config = config.clone();
        let index_name = index_name.clone();
        futures::executor::block_on(async { WebMcpHandler::new(config, index_name).await.unwrap() })
    });

    ct.cancelled().await;
    Ok(())
}

/// Helper to convert JSON to Map for schema
fn create_schema(schema: Value) -> Map<String, Value> {
    schema.as_object().cloned().unwrap_or_default()
}

/// Handler for web-related MCP requests
#[derive(Clone)]
struct WebMcpHandler {
    #[allow(dead_code)]
    config: Config,
    index_name: Option<String>,
}

impl WebMcpHandler {
    async fn new(config: Config, index_name: Option<String>) -> Result<Self> {
        Ok(Self { config, index_name })
    }

    fn get_index_name(&self, args: &Value) -> Option<String> {
        args.get("index")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .or_else(|| self.index_name.clone())
    }

    fn create_tools() -> Vec<Tool> {
        vec![
            Tool {
                name: Cow::Borrowed("web_search"),
                title: Some("Web Search".to_string()),
                description: Some(Cow::Borrowed(
                    "Search the web for information on a topic and synthesize an answer. Can optionally include code context.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "query": {
                            "type": "string",
                            "description": "The search query"
                        },
                        "include_code": {
                            "type": "boolean",
                            "description": "Include code index for context"
                        },
                        "index": {
                            "type": "string",
                            "description": "Index name for code context"
                        },
                        "terse": {
                            "type": "boolean",
                            "description": "Use terse output mode (shorter answers)"
                        }
                    },
                    "required": ["query"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("web_research"),
                title: Some("Web Research".to_string()),
                description: Some(Cow::Borrowed(
                    "Conduct deep research on a topic. Generates a comprehensive report with multiple sections, key findings, and recommendations.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "query": {
                            "type": "string",
                            "description": "The research topic or question"
                        }
                    },
                    "required": ["query"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
        ]
    }

    async fn handle_web_search(&self, args: &Value) -> Result<Value, McpError> {
        let query = args
            .get("query")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("query is required", None))?;

        let include_code = args
            .get("include_code")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let terse = args.get("terse").and_then(|v| v.as_bool()).unwrap_or(false);
        let index_name = self.get_index_name(args);

        let result = if terse {
            commands::web_search_terse(query, include_code, index_name.as_deref(), terse)
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?
        } else {
            commands::web_search(query, include_code, index_name.as_deref())
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?
        };

        Ok(json!({
            "query": result.query,
            "answer": result.answer.answer,
            "web_sources": result.answer.web_sources.iter().map(|s| json!({
                "title": s.title,
                "url": s.url,
                "excerpt": s.excerpt
            })).collect::<Vec<_>>(),
            "code_references": result.answer.code_references.iter().map(|r| json!({
                "file_path": r.file_path,
                "start_line": r.start_line,
                "end_line": r.end_line,
                "content": r.content
            })).collect::<Vec<_>>()
        }))
    }

    async fn handle_web_research(&self, args: &Value) -> Result<Value, McpError> {
        let query = args
            .get("query")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("query is required", None))?;

        let result = commands::research(query)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "topic": result.report.topic,
            "summary": result.report.summary,
            "sections": result.report.sections.iter().map(|s| json!({
                "heading": s.heading,
                "content": s.content,
                "sources": s.sources
            })).collect::<Vec<_>>(),
            "sources": result.report.sources.iter().map(|s| json!({
                "title": s.title,
                "url": s.url,
                "excerpt": s.excerpt
            })).collect::<Vec<_>>()
        }))
    }
}

impl ServerHandler for WebMcpHandler {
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
                name: "ctx-web".to_string(),
                title: Some("Web Search & Research".to_string()),
                version: env!("CARGO_PKG_VERSION").to_string(),
                icons: None,
                website_url: None,
            },
            instructions: Some(
                "This server provides web search and research tools. \
                 Use web_search to find information on the web, and web_research \
                 for comprehensive research reports on complex topics."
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
            "web_search" => self.handle_web_search(&args_value).await,
            "web_research" => self.handle_web_research(&args_value).await,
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
