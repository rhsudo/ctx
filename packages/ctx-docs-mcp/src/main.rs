//! ctx-docs-mcp: MCP server for documentation management
//!
//! This binary provides documentation MCP tools as a standalone server.
//!
//! # Usage
//!
//! ```bash
//! # Start with stdio transport (default)
//! ctx-docs-mcp
//!
//! # Start with SSE transport
//! ctx-docs-mcp --sse --host 127.0.0.1 --port 8085
//!
//! # Specify index for docgen
//! ctx-docs-mcp --index my-project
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
use ctx_docs::commands;

/// MCP server for ctx-docs - documentation management tools
#[derive(Parser)]
#[command(name = "ctx-docs-mcp")]
#[command(about = "MCP server for ctx-docs - provides documentation tools for LLM integration")]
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
    #[arg(long, default_value = "8085")]
    port: u16,

    /// Index name for docgen (defaults to current directory)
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
            "Starting ctx-docs-mcp with SSE transport on {}:{}",
            cli.host,
            cli.port
        );
        serve_sse(&cli.host, cli.port, config, index_name).await?;
    } else {
        tracing::info!("Starting ctx-docs-mcp with stdio transport");
        serve_stdio(config, index_name).await?;
    }

    Ok(())
}

async fn serve_stdio(config: Config, index_name: Option<String>) -> Result<()> {
    let handler = DocsMcpHandler::new(config, index_name).await?;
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
        futures::executor::block_on(async {
            DocsMcpHandler::new(config, index_name).await.unwrap()
        })
    });

    ct.cancelled().await;
    Ok(())
}

/// Helper to convert JSON to Map for schema
fn create_schema(schema: Value) -> Map<String, Value> {
    schema.as_object().cloned().unwrap_or_default()
}

/// Handler for docs-related MCP requests
#[derive(Clone)]
struct DocsMcpHandler {
    #[allow(dead_code)]
    config: Config,
    index_name: String,
}

impl DocsMcpHandler {
    async fn new(config: Config, index_name: Option<String>) -> Result<Self> {
        let index_name = index_name.unwrap_or_else(|| {
            std::env::current_dir()
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                .unwrap_or_else(|| "default".to_string())
        });
        Ok(Self {
            config,
            index_name,
        })
    }

    fn create_tools() -> Vec<Tool> {
        vec![
            Tool {
                name: Cow::Borrowed("index_docs"),
                title: Some("Index Documentation".to_string()),
                description: Some(Cow::Borrowed(
                    "Index documentation from a URL or local path. Creates a searchable collection.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "source": {
                            "type": "string",
                            "description": "Source URL or local path to documentation"
                        },
                        "collection_name": {
                            "type": "string",
                            "description": "Name for the documentation collection"
                        }
                    },
                    "required": ["source", "collection_name"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("search_docs"),
                title: Some("Search Documentation".to_string()),
                description: Some(Cow::Borrowed(
                    "Search indexed documentation for relevant content.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "collection": {
                            "type": "string",
                            "description": "Collection name to search"
                        },
                        "query": {
                            "type": "string",
                            "description": "Search query"
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Maximum number of results (default 10)"
                        }
                    },
                    "required": ["collection", "query"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("list_docs"),
                title: Some("List Documentation Collections".to_string()),
                description: Some(Cow::Borrowed(
                    "List all indexed documentation collections.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {}
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("summarize_docs"),
                title: Some("Summarize Documentation".to_string()),
                description: Some(Cow::Borrowed(
                    "Generate a comprehensive summary of indexed documentation.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "collection": {
                            "type": "string",
                            "description": "Collection name to summarize"
                        }
                    },
                    "required": ["collection"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("generate_docs"),
                title: Some("Generate Documentation".to_string()),
                description: Some(Cow::Borrowed(
                    "Generate mdbook-compatible documentation for an indexed codebase using AI. \
                     Analyzes code structure and produces comprehensive documentation sections.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "output": {
                            "type": "string",
                            "description": "Output directory for generated documentation (default: ./docs)"
                        },
                        "index": {
                            "type": "string",
                            "description": "Index name to generate documentation for (defaults to current index)"
                        },
                        "sections": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Specific sections to generate (e.g., ['overview', 'getting-started']). Generates all if not specified."
                        },
                        "force": {
                            "type": "boolean",
                            "description": "Force regeneration of all sections even if they exist (default: false)"
                        },
                        "dry_run": {
                            "type": "boolean",
                            "description": "Show plan without writing files (default: false)"
                        }
                    }
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
        ]
    }

    async fn handle_index_docs(&self, args: &Value) -> Result<Value, McpError> {
        let source = args
            .get("source")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("source is required", None))?;

        let collection_name = args
            .get("collection_name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("collection_name is required", None))?;

        let result = commands::index_docs(source, collection_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "collection_name": result.collection_name,
            "source": result.source,
            "pages_indexed": result.pages_indexed,
            "chunks_created": result.chunks_created
        }))
    }

    async fn handle_search_docs(&self, args: &Value) -> Result<Value, McpError> {
        let collection = args
            .get("collection")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("collection is required", None))?;

        let query = args
            .get("query")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("query is required", None))?;

        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;

        let result = commands::search_docs(collection, query, limit)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "collection_name": result.collection_name,
            "query": result.query,
            "results": result.results.iter().map(|r| json!({
                "title": r.title,
                "source": r.source,
                "score": r.score,
                "content": r.content
            })).collect::<Vec<_>>(),
            "count": result.count
        }))
    }

    async fn handle_list_docs(&self) -> Result<Value, McpError> {
        let result = commands::list_docs()
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "collections": result.collections.iter().map(|c| json!({
                "name": c.name,
                "page_count": c.page_count
            })).collect::<Vec<_>>()
        }))
    }

    async fn handle_summarize_docs(&self, args: &Value) -> Result<Value, McpError> {
        let collection = args
            .get("collection")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("collection is required", None))?;

        let result = commands::summarize_docs(collection)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "collection_name": result.collection_name,
            "overview": result.summary.overview,
            "sections": result.summary.sections.iter().map(|s| json!({
                "title": s.title,
                "summary": s.summary
            })).collect::<Vec<_>>()
        }))
    }

    async fn handle_generate_docs(&self, args: &Value) -> Result<Value, McpError> {
        let output = args
            .get("output")
            .and_then(|v| v.as_str())
            .unwrap_or("./docs");

        let index = args
            .get("index")
            .and_then(|v| v.as_str())
            .unwrap_or(&self.index_name);

        let sections: Option<Vec<String>> = args
            .get("sections")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            });

        let force = args.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
        let dry_run = args
            .get("dry_run")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let result = commands::generate_docs(index, output, sections, force, dry_run, false)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "success": true,
            "output_path": result.output_path,
            "sections_generated": result.sections_generated.iter().map(|s| json!({
                "name": s.name,
                "path": s.path,
                "word_count": s.word_count
            })).collect::<Vec<_>>(),
            "sections_enhanced": result.sections_enhanced.iter().map(|s| json!({
                "name": s.name,
                "path": s.path,
                "words_added": s.words_added
            })).collect::<Vec<_>>(),
            "total_word_count": result.total_word_count,
            "dry_run": dry_run
        }))
    }
}

impl ServerHandler for DocsMcpHandler {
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
                name: "ctx-docs".to_string(),
                title: Some("Documentation Management".to_string()),
                version: env!("CARGO_PKG_VERSION").to_string(),
                icons: None,
                website_url: None,
            },
            instructions: Some(
                "This server provides documentation management tools. \
                 Use index_docs to index documentation from URLs, search_docs to search, \
                 summarize_docs for summaries, and generate_docs for AI-powered doc generation."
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
            "index_docs" => self.handle_index_docs(&args_value).await,
            "search_docs" => self.handle_search_docs(&args_value).await,
            "list_docs" => self.handle_list_docs().await,
            "summarize_docs" => self.handle_summarize_docs(&args_value).await,
            "generate_docs" => self.handle_generate_docs(&args_value).await,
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
