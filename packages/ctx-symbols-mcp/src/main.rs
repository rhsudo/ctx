//! ctx-symbols-mcp: MCP server for symbol analysis
//!
//! This binary provides symbol-related MCP tools as a standalone server.
//!
//! # Usage
//!
//! ```bash
//! # Start with stdio transport (default)
//! ctx-symbols-mcp
//!
//! # Start with SSE transport
//! ctx-symbols-mcp --sse --host 127.0.0.1 --port 8081
//!
//! # Specify index
//! ctx-symbols-mcp --index my-project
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
use ctx_symbols::{SymbolKind, SymbolStore, TypeHierarchyDirection};

/// MCP server for ctx-symbols - symbol analysis tools
#[derive(Parser)]
#[command(name = "ctx-symbols-mcp")]
#[command(about = "MCP server for ctx-symbols - provides symbol analysis tools for LLM integration")]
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
    #[arg(long, default_value = "8081")]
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
            "Starting ctx-symbols-mcp with SSE transport on {}:{}",
            cli.host,
            cli.port
        );
        serve_sse(&cli.host, cli.port, config, index_name).await?;
    } else {
        tracing::info!("Starting ctx-symbols-mcp with stdio transport");
        serve_stdio(config, index_name).await?;
    }

    Ok(())
}

async fn serve_stdio(config: Config, index_name: Option<String>) -> Result<()> {
    let handler = SymbolsMcpHandler::new(config, index_name).await?;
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
            SymbolsMcpHandler::new(config, index_name).await.unwrap()
        })
    });

    ct.cancelled().await;
    Ok(())
}

/// Helper to convert JSON to Map for schema
fn create_schema(schema: Value) -> Map<String, Value> {
    schema.as_object().cloned().unwrap_or_default()
}

/// Handler for symbol-related MCP requests
#[derive(Clone)]
struct SymbolsMcpHandler {
    config: Config,
    index_name: Option<String>,
}

impl SymbolsMcpHandler {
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
                name: Cow::Borrowed("find_symbol"),
                title: Some("Find Symbol".to_string()),
                description: Some(Cow::Borrowed(
                    "Find symbols (functions, classes, structs, traits) by name",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "name": {
                            "type": "string",
                            "description": "Symbol name to search for"
                        },
                        "kind": {
                            "type": "string",
                            "description": "Symbol kind filter",
                            "enum": ["function", "method", "class", "struct", "trait", "interface", "type", "constant", "module", "enum"]
                        },
                        "file": {
                            "type": "string",
                            "description": "Filter by file path"
                        },
                        "index": {
                            "type": "string",
                            "description": "Index name to search"
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Maximum results (default 20)"
                        }
                    },
                    "required": ["name"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("find_definition"),
                title: Some("Find Definition".to_string()),
                description: Some(Cow::Borrowed(
                    "Find the definition location of a symbol",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "name": {
                            "type": "string",
                            "description": "Symbol name"
                        },
                        "index": {
                            "type": "string",
                            "description": "Index name"
                        }
                    },
                    "required": ["name"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("find_references"),
                title: Some("Find References".to_string()),
                description: Some(Cow::Borrowed(
                    "Find all references to a symbol",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "name": {
                            "type": "string",
                            "description": "Symbol name"
                        },
                        "index": {
                            "type": "string",
                            "description": "Index name"
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Maximum results (default 50)"
                        }
                    },
                    "required": ["name"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("call_graph"),
                title: Some("Call Graph".to_string()),
                description: Some(Cow::Borrowed(
                    "Get the call graph for a function (callers or callees)",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "name": {
                            "type": "string",
                            "description": "Function/method name"
                        },
                        "direction": {
                            "type": "string",
                            "description": "Direction: callers, callees, or both",
                            "enum": ["callers", "callees", "both"],
                            "default": "both"
                        },
                        "depth": {
                            "type": "integer",
                            "description": "Maximum depth (default 2)"
                        },
                        "index": {
                            "type": "string",
                            "description": "Index name"
                        }
                    },
                    "required": ["name"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("find_implementations"),
                title: Some("Find Implementations".to_string()),
                description: Some(Cow::Borrowed(
                    "Find implementations of a trait or interface",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "name": {
                            "type": "string",
                            "description": "Trait or interface name"
                        },
                        "index": {
                            "type": "string",
                            "description": "Index name"
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Maximum results (default 50)"
                        }
                    },
                    "required": ["name"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("type_hierarchy"),
                title: Some("Type Hierarchy".to_string()),
                description: Some(Cow::Borrowed(
                    "Get the type hierarchy (supertypes and/or subtypes)",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "name": {
                            "type": "string",
                            "description": "Type name"
                        },
                        "direction": {
                            "type": "string",
                            "description": "Direction: supertypes, subtypes, or both",
                            "enum": ["supertypes", "subtypes", "both"],
                            "default": "both"
                        },
                        "depth": {
                            "type": "integer",
                            "description": "Maximum depth (default 3)"
                        },
                        "index": {
                            "type": "string",
                            "description": "Index name"
                        }
                    },
                    "required": ["name"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("impact_analysis"),
                title: Some("Impact Analysis".to_string()),
                description: Some(Cow::Borrowed(
                    "Analyze the impact of changes to a symbol (who would be affected)",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "name": {
                            "type": "string",
                            "description": "Symbol name to analyze"
                        },
                        "depth": {
                            "type": "integer",
                            "description": "Maximum depth (default 3)"
                        },
                        "index": {
                            "type": "string",
                            "description": "Index name"
                        }
                    },
                    "required": ["name"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("find_generic_instantiations"),
                title: Some("Find Generic Instantiations".to_string()),
                description: Some(Cow::Borrowed(
                    "Find instantiations of a generic type (e.g., Vec<String>, Result<T, E>)",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "type": {
                            "type": "string",
                            "description": "Generic type name (e.g., Vec, Option, Result)"
                        },
                        "index": {
                            "type": "string",
                            "description": "Index name"
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Maximum results (default 50)"
                        }
                    },
                    "required": ["type"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
        ]
    }

    async fn handle_find_symbol(&self, args: &Value) -> Result<Value, McpError> {
        let name = args
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("name is required", None))?;

        let kind = args
            .get("kind")
            .and_then(|v| v.as_str())
            .and_then(SymbolKind::parse);

        let file = args.get("file").and_then(|v| v.as_str());
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
        let index_name = self.get_index_name(args);

        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let results = store
            .find_by_name(name, kind, file, limit)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "symbols": results.iter().map(|r| json!({
                "name": r.symbol.name,
                "qualified_name": r.symbol.qualified_name,
                "kind": r.symbol.kind.as_str(),
                "file_path": r.symbol.file_path,
                "start_line": r.symbol.start_line,
                "end_line": r.symbol.end_line,
                "signature": r.symbol.signature,
                "visibility": r.symbol.visibility.as_str(),
                "score": r.score
            })).collect::<Vec<_>>(),
            "count": results.len()
        }))
    }

    async fn handle_find_definition(&self, args: &Value) -> Result<Value, McpError> {
        let name = args
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("name is required", None))?;

        let index_name = self.get_index_name(args);

        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let result = store
            .find_definition(name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        match result {
            Some(symbol) => Ok(json!({
                "name": symbol.name,
                "qualified_name": symbol.qualified_name,
                "kind": symbol.kind.as_str(),
                "file_path": symbol.file_path,
                "start_line": symbol.start_line,
                "end_line": symbol.end_line,
                "signature": symbol.signature,
                "visibility": symbol.visibility.as_str()
            })),
            None => Ok(json!({
                "error": format!("No definition found for '{}'", name)
            })),
        }
    }

    async fn handle_find_references(&self, args: &Value) -> Result<Value, McpError> {
        let name = args
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("name is required", None))?;

        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
        let index_name = self.get_index_name(args);

        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let results = store
            .find_references_to(name, limit)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "references": results.iter().map(|s| json!({
                "name": s.name,
                "qualified_name": s.qualified_name,
                "kind": s.kind.as_str(),
                "file_path": s.file_path,
                "line": s.start_line
            })).collect::<Vec<_>>(),
            "count": results.len()
        }))
    }

    async fn handle_call_graph(&self, args: &Value) -> Result<Value, McpError> {
        let name = args
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("name is required", None))?;

        let direction = args
            .get("direction")
            .and_then(|v| v.as_str())
            .unwrap_or("both");

        let depth = args.get("depth").and_then(|v| v.as_u64()).unwrap_or(2) as u32;
        let index_name = self.get_index_name(args);

        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let mut result = json!({});

        if direction == "callers" || direction == "both" {
            let callers = store
                .get_callers(name, depth)
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            result["callers"] = serde_json::to_value(&callers).unwrap_or_default();
        }

        if direction == "callees" || direction == "both" {
            let callees = store
                .get_callees(name, depth)
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            result["callees"] = serde_json::to_value(&callees).unwrap_or_default();
        }

        Ok(result)
    }

    async fn handle_find_implementations(&self, args: &Value) -> Result<Value, McpError> {
        let name = args
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("name is required", None))?;

        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
        let index_name = self.get_index_name(args);

        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let results = store
            .find_implementations(name, limit)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "implementations": results.iter().map(|s| json!({
                "name": s.name,
                "qualified_name": s.qualified_name,
                "kind": s.kind.as_str(),
                "file_path": s.file_path,
                "line": s.start_line,
                "signature": s.signature
            })).collect::<Vec<_>>(),
            "count": results.len()
        }))
    }

    async fn handle_type_hierarchy(&self, args: &Value) -> Result<Value, McpError> {
        let name = args
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("name is required", None))?;

        let direction = args
            .get("direction")
            .and_then(|v| v.as_str())
            .and_then(TypeHierarchyDirection::parse)
            .unwrap_or(TypeHierarchyDirection::Both);

        let depth = args.get("depth").and_then(|v| v.as_u64()).unwrap_or(3) as u32;
        let index_name = self.get_index_name(args);

        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let hierarchy = store
            .get_type_hierarchy(name, direction, depth)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(serde_json::to_value(&hierarchy).unwrap_or_default())
    }

    async fn handle_impact_analysis(&self, args: &Value) -> Result<Value, McpError> {
        let name = args
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("name is required", None))?;

        let depth = args.get("depth").and_then(|v| v.as_u64()).unwrap_or(3) as u32;
        let index_name = self.get_index_name(args);

        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let impact = store
            .impact_analysis(name, depth)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(serde_json::to_value(&impact).unwrap_or_default())
    }

    async fn handle_find_generic_instantiations(&self, args: &Value) -> Result<Value, McpError> {
        let type_name = args
            .get("type")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("type is required", None))?;

        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
        let index_name = self.get_index_name(args);

        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let results = store
            .find_generic_instantiations(type_name, limit)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "instantiations": results.iter().map(|inst| json!({
                "generic_type": inst.generic_type,
                "type_arguments": inst.type_arguments,
                "file_path": inst.file_path,
                "line": inst.line,
                "context": inst.context
            })).collect::<Vec<_>>(),
            "count": results.len()
        }))
    }
}

impl ServerHandler for SymbolsMcpHandler {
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
                name: "ctx-symbols".to_string(),
                title: Some("Symbol Analysis".to_string()),
                version: env!("CARGO_PKG_VERSION").to_string(),
                icons: None,
                website_url: None,
            },
            instructions: Some(
                "This server provides symbol analysis tools for code intelligence. \
                 Use find_symbol to search symbols, call_graph to analyze call relationships, \
                 and impact_analysis to understand the impact of changes."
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
            "find_symbol" => self.handle_find_symbol(&args_value).await,
            "find_definition" => self.handle_find_definition(&args_value).await,
            "find_references" => self.handle_find_references(&args_value).await,
            "call_graph" => self.handle_call_graph(&args_value).await,
            "find_implementations" => self.handle_find_implementations(&args_value).await,
            "type_hierarchy" => self.handle_type_hierarchy(&args_value).await,
            "impact_analysis" => self.handle_impact_analysis(&args_value).await,
            "find_generic_instantiations" => {
                self.handle_find_generic_instantiations(&args_value).await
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
