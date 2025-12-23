//! ctx-git-mcp: MCP server for git analysis
//!
//! This binary provides git-aware MCP tools as a standalone server.
//!
//! # Usage
//!
//! ```bash
//! # Start with stdio transport (default)
//! ctx-git-mcp
//!
//! # Start with SSE transport
//! ctx-git-mcp --sse --host 127.0.0.1 --port 8083
//!
//! # Specify index
//! ctx-git-mcp --index my-project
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
use ctx_git::commands;

/// MCP server for ctx-git - git analysis tools
#[derive(Parser)]
#[command(name = "ctx-git-mcp")]
#[command(about = "MCP server for ctx-git - provides git analysis tools for LLM integration")]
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
    #[arg(long, default_value = "8083")]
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
            "Starting ctx-git-mcp with SSE transport on {}:{}",
            cli.host,
            cli.port
        );
        serve_sse(&cli.host, cli.port, config, index_name).await?;
    } else {
        tracing::info!("Starting ctx-git-mcp with stdio transport");
        serve_stdio(config, index_name).await?;
    }

    Ok(())
}

async fn serve_stdio(config: Config, index_name: Option<String>) -> Result<()> {
    let handler = GitMcpHandler::new(config, index_name).await?;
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
        futures::executor::block_on(async { GitMcpHandler::new(config, index_name).await.unwrap() })
    });

    ct.cancelled().await;
    Ok(())
}

/// Helper to convert JSON to Map for schema
fn create_schema(schema: Value) -> Map<String, Value> {
    schema.as_object().cloned().unwrap_or_default()
}

/// Handler for git-related MCP requests
#[derive(Clone)]
struct GitMcpHandler {
    #[allow(dead_code)]
    config: Config,
    index_name: Option<String>,
}

impl GitMcpHandler {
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
                name: Cow::Borrowed("diff_analyze"),
                title: Some("Diff Analyze".to_string()),
                description: Some(Cow::Borrowed(
                    "Analyze a git diff range and find affected code with impact analysis",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "range": {
                            "type": "string",
                            "description": "Git range to analyze (e.g., HEAD~5..HEAD, main..feature)"
                        },
                        "index": {
                            "type": "string",
                            "description": "Index name for impact analysis"
                        },
                        "files_only": {
                            "type": "boolean",
                            "description": "Only return changed files without impact analysis"
                        }
                    },
                    "required": ["range"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("blame_search"),
                title: Some("Blame Search".to_string()),
                description: Some(Cow::Borrowed(
                    "Search git blame for commits matching a query (author, message, or SHA)",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "query": {
                            "type": "string",
                            "description": "Search query to match against commit messages, authors, or SHAs"
                        },
                        "files": {
                            "type": "array",
                            "items": {"type": "string"},
                            "description": "Files to search (defaults to all tracked files)"
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Maximum results to return (default 20)"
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
                name: Cow::Borrowed("change_impact"),
                title: Some("Change Impact".to_string()),
                description: Some(Cow::Borrowed(
                    "Analyze the impact of changes to a file using symbol analysis",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "file": {
                            "type": "string",
                            "description": "File path to analyze"
                        },
                        "index": {
                            "type": "string",
                            "description": "Index name for symbol analysis"
                        },
                        "transitive": {
                            "type": "boolean",
                            "description": "Include transitive callers in analysis"
                        }
                    },
                    "required": ["file"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
        ]
    }

    async fn handle_diff_analyze(&self, args: &Value) -> Result<Value, McpError> {
        let range = args
            .get("range")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("range is required", None))?;

        let files_only = args
            .get("files_only")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let index_name = self.get_index_name(args);

        if files_only {
            let diff = commands::analyze_diff_files_only(range)
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;

            Ok(json!({
                "base_ref": diff.base_ref,
                "head_ref": diff.head_ref,
                "total_additions": diff.total_additions,
                "total_deletions": diff.total_deletions,
                "changed_files": diff.changed_files.iter().map(|f| json!({
                    "path": f.path,
                    "change_type": format!("{:?}", f.change_type).to_lowercase(),
                    "additions": f.additions,
                    "deletions": f.deletions
                })).collect::<Vec<_>>(),
                "summary": {
                    "files_added": diff.summary.files_added,
                    "files_modified": diff.summary.files_modified,
                    "files_deleted": diff.summary.files_deleted,
                    "files_renamed": diff.summary.files_renamed
                }
            }))
        } else {
            let result = commands::analyze_diff(range, &index_name)
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;

            let mut response = json!({
                "base_ref": result.diff.base_ref,
                "head_ref": result.diff.head_ref,
                "total_additions": result.diff.total_additions,
                "total_deletions": result.diff.total_deletions,
                "changed_files": result.diff.changed_files.iter().map(|f| json!({
                    "path": f.path,
                    "change_type": format!("{:?}", f.change_type).to_lowercase(),
                    "additions": f.additions,
                    "deletions": f.deletions
                })).collect::<Vec<_>>()
            });

            if let Some(impact) = result.impact {
                response["impact"] = json!({
                    "overall_impact_score": impact.overall_impact_score,
                    "risk_level": impact.risk_level.as_str(),
                    "total_affected_files": impact.total_affected_files,
                    "recommendations": impact.recommendations,
                    "file_impacts": impact.file_impacts.iter().map(|fi| json!({
                        "file": fi.file,
                        "impact_score": fi.impact_score,
                        "symbols": fi.symbols,
                        "direct_caller_count": fi.direct_caller_count,
                        "dependent_files": fi.dependent_files
                    })).collect::<Vec<_>>()
                });
            }

            Ok(response)
        }
    }

    async fn handle_blame_search(&self, args: &Value) -> Result<Value, McpError> {
        let query = args
            .get("query")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("query is required", None))?;

        let files = args.get("files").and_then(|v| v.as_array()).map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        });

        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;

        let results = commands::search_blame(query, files, limit)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "results": results.iter().map(|r| json!({
                "file": r.file,
                "start_line": r.entry.start_line,
                "end_line": r.entry.end_line,
                "commit_sha": r.entry.commit_sha,
                "short_sha": r.entry.short_sha,
                "author": r.entry.author,
                "email": r.entry.email,
                "message": r.entry.message,
                "timestamp": r.entry.timestamp
            })).collect::<Vec<_>>(),
            "count": results.len()
        }))
    }

    async fn handle_change_impact(&self, args: &Value) -> Result<Value, McpError> {
        let file = args
            .get("file")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("file is required", None))?;

        let transitive = args
            .get("transitive")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let index_name = self.get_index_name(args);

        let result = commands::analyze_change_impact(file, &index_name, transitive)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let mut response = json!({
            "file": result.file_impact.file,
            "impact_score": result.file_impact.impact_score,
            "symbols": result.file_impact.symbols,
            "direct_caller_count": result.file_impact.direct_caller_count,
            "transitive_caller_count": result.file_impact.transitive_caller_count,
            "dependent_files": result.file_impact.dependent_files
        });

        if let Some(callers) = result.transitive_callers {
            response["transitive_callers"] = json!(callers
                .iter()
                .map(|c| json!({
                    "name": c.name,
                    "file_path": c.file_path,
                    "line": c.line,
                    "depth": c.depth
                }))
                .collect::<Vec<_>>());
        }

        Ok(response)
    }
}

impl ServerHandler for GitMcpHandler {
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
                name: "ctx-git".to_string(),
                title: Some("Git Analysis".to_string()),
                version: env!("CARGO_PKG_VERSION").to_string(),
                icons: None,
                website_url: None,
            },
            instructions: Some(
                "This server provides git-aware code analysis tools. \
                 Use diff_analyze to analyze changes, blame_search to find commits, \
                 and change_impact to understand the impact of file changes."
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
            "diff_analyze" => self.handle_diff_analyze(&args_value).await,
            "blame_search" => self.handle_blame_search(&args_value).await,
            "change_impact" => self.handle_change_impact(&args_value).await,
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
