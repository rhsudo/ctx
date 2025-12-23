//! Core MCP server for ctx - provides search_code, list_files, and get_file tools
//!
//! For additional MCP tools, use the domain-specific MCP servers:
//! - ctx-symbols-mcp: Symbol analysis tools
//! - ctx-ai-mcp: AI-powered code assistance tools
//! - ctx-git-mcp: Git analysis tools
//! - ctx-web-mcp: Web research tools
//! - ctx-docs-mcp: Documentation tools

use anyhow::Result;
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

use crate::search::{
    HybridSearch, ProbeSearch, QueryContext, SearchEngine, SearchFilter, SearchResult,
};
use ctx_core::config::Config;
use ctx_core::observability::{SpanKind, TracingContext};

/// MCP Server for ctx - exposes core search functionality
pub struct McpServer {
    config: Config,
    index_name: Option<String>,
    /// Root directory for resolving relative file paths
    root_path: Option<PathBuf>,
}

impl McpServer {
    pub fn new(config: Config, index_name: Option<String>, root_path: Option<PathBuf>) -> Self {
        Self {
            config,
            index_name,
            root_path,
        }
    }

    /// Start the MCP server with stdio transport
    pub async fn serve_stdio(&self) -> Result<()> {
        tracing::info!("Starting MCP server with stdio transport");

        let handler = McpHandler::new(
            self.config.clone(),
            self.index_name.clone(),
            self.root_path.clone(),
        )
        .await?;
        let transport = stdio();

        let server = serve_server(handler, transport).await?;
        server.waiting().await?;

        Ok(())
    }

    /// Start the MCP server with SSE transport
    pub async fn serve_sse(&self, host: &str, port: u16) -> Result<()> {
        tracing::info!(
            "Starting MCP server with SSE transport on {}:{}",
            host,
            port
        );

        let config = self.config.clone();
        let index_name = self.index_name.clone();
        let root_path = self.root_path.clone();

        let addr: SocketAddr = format!("{}:{}", host, port).parse()?;
        let sse_server = SseServer::serve(addr).await?;

        let ct = sse_server.with_service(move || {
            let config = config.clone();
            let index_name = index_name.clone();
            let root_path = root_path.clone();
            futures::executor::block_on(async {
                McpHandler::new(config, index_name, root_path)
                    .await
                    .unwrap()
            })
        });

        // Wait for cancellation
        ct.cancelled().await;
        Ok(())
    }
}

/// Helper to convert JSON to Map for schema
fn create_schema(schema: Value) -> Map<String, Value> {
    schema.as_object().cloned().unwrap_or_default()
}

/// Handler for MCP requests
#[derive(Clone)]
struct McpHandler {
    search_engine: Arc<SearchEngine>,
    hybrid_search: Option<Arc<HybridSearch>>,
    probe_search: Option<Arc<ProbeSearch>>,
    /// Optional index name. When None, searches across all available indexes.
    index_name: Option<String>,
    #[allow(dead_code)]
    config: Config,
    /// Root directory for resolving relative file paths
    root_path: Option<PathBuf>,
}

impl McpHandler {
    async fn new(
        config: Config,
        index_name: Option<String>,
        root_path: Option<PathBuf>,
    ) -> Result<Self> {
        let search_engine = Arc::new(SearchEngine::new(config.clone()).await?);

        // Create HybridSearch and ProbeSearch if probe is enabled and root_path is set
        let (hybrid_search, probe_search) =
            if let (true, Some(path)) = (config.probe.enabled, root_path.as_ref()) {
                let rrf_k = config.probe.rrf_k;
                (
                    Some(Arc::new(HybridSearch::with_rrf_k(path, rrf_k))),
                    Some(Arc::new(ProbeSearch::new(path))),
                )
            } else {
                (None, None)
            };

        Ok(Self {
            search_engine,
            hybrid_search,
            probe_search,
            index_name,
            config,
            root_path,
        })
    }

    fn create_tools() -> Vec<Tool> {
        vec![
            Tool {
                name: Cow::Borrowed("search_code"),
                title: Some("Search Code".to_string()),
                description: Some(Cow::Borrowed(
                    "Search the indexed codebase using semantic search. \
                    Returns relevant code snippets with file paths and line numbers. \
                    Use this to find implementations, understand code patterns, or locate specific functionality.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "query": {
                            "type": "string",
                            "description": "Natural language search query describing what you're looking for"
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Maximum number of results to return (default: 10)",
                            "default": 10
                        },
                        "hybrid": {
                            "type": "boolean",
                            "description": "Use hybrid search combining semantic and lexical search (default: true)",
                            "default": true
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
                name: Cow::Borrowed("list_files"),
                title: Some("List Files".to_string()),
                description: Some(Cow::Borrowed(
                    "List files in the codebase. Optionally filter by pattern (glob or substring). \
                    Use this to explore the project structure or find files by name/extension.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "pattern": {
                            "type": "string",
                            "description": "Optional filter pattern (glob like '*.rs' or substring match)"
                        }
                    }
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("get_file"),
                title: Some("Get File".to_string()),
                description: Some(Cow::Borrowed(
                    "Read the contents of a file. Optionally specify line range. \
                    Use this to examine specific files or code sections.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "Relative path to the file from project root"
                        },
                        "start_line": {
                            "type": "integer",
                            "description": "Start line number (1-based, inclusive)"
                        },
                        "end_line": {
                            "type": "integer",
                            "description": "End line number (1-based, inclusive)"
                        }
                    },
                    "required": ["path"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("query_structure"),
                title: Some("Query Code Structure".to_string()),
                description: Some(Cow::Borrowed(
                    "Search for code structures using AST pattern matching. \
                    Use patterns like 'fn $NAME($$$PARAMS) $$$' for Rust functions, \
                    'def $NAME($$$PARAMS): $$$BODY' for Python, or \
                    'function $NAME($$$PARAMS) { $$$BODY }' for JavaScript/TypeScript. \
                    $NAME matches identifiers, $$$ matches any sequence of code.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "pattern": {
                            "type": "string",
                            "description": "AST pattern to match (e.g., 'fn $NAME($$$PARAMS) $$$' for Rust functions)"
                        },
                        "language": {
                            "type": "string",
                            "description": "Programming language: rust, python, typescript, javascript, go, java, cpp, c, ruby, php, swift, csharp"
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Maximum number of results to return (default: 10)",
                            "default": 10
                        }
                    },
                    "required": ["pattern", "language"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
        ]
    }

    /// Get all index names to search. If a specific index is configured, returns that.
    /// Otherwise, discovers all available code indexes.
    async fn get_search_indexes(&self) -> Result<Vec<String>, McpError> {
        if let Some(ref idx) = self.index_name {
            return Ok(vec![idx.clone()]);
        }

        // Discover all indexes
        self.search_engine.discover_indexes().await.map_err(|e| {
            McpError::internal_error(format!("Failed to discover indexes: {}", e), None)
        })
    }

    /// Search code across indexes
    async fn search_code(
        &self,
        query: &str,
        limit: usize,
        hybrid: bool,
    ) -> Result<Vec<SearchResult>, McpError> {
        let indexes = self.get_search_indexes().await?;

        let context = QueryContext::for_code_search();
        let filter = SearchFilter::default();

        // Search across all indexes and combine results
        let mut all_results = Vec::new();

        for index_name in indexes {
            let results = if hybrid {
                if let Some(ref hybrid_engine) = self.hybrid_search {
                    if hybrid_engine.is_lexical_available() {
                        hybrid_engine
                            .hybrid_search(
                                &self.search_engine,
                                &index_name,
                                query,
                                limit,
                                &context,
                                &filter,
                            )
                            .await
                            .map_err(|e| {
                                McpError::internal_error(format!("Search failed: {}", e), None)
                            })?
                    } else {
                        self.search_engine
                            .search_with_filters(&index_name, query, limit, &context, &filter)
                            .await
                            .map_err(|e| {
                                McpError::internal_error(format!("Search failed: {}", e), None)
                            })?
                    }
                } else {
                    self.search_engine
                        .search_with_filters(&index_name, query, limit, &context, &filter)
                        .await
                        .map_err(|e| {
                            McpError::internal_error(format!("Search failed: {}", e), None)
                        })?
                }
            } else {
                self.search_engine
                    .search_with_filters(&index_name, query, limit, &context, &filter)
                    .await
                    .map_err(|e| McpError::internal_error(format!("Search failed: {}", e), None))?
            };

            all_results.extend(results);
        }

        // Sort by score and limit
        all_results.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        all_results.truncate(limit);

        Ok(all_results)
    }

    /// List files in the root directory
    fn list_files(&self, pattern: Option<&str>) -> Result<Vec<String>, McpError> {
        let root = self
            .root_path
            .as_ref()
            .ok_or_else(|| McpError::invalid_params("No root path configured", None))?;

        let mut files = Vec::new();
        let walker = ignore::WalkBuilder::new(root)
            .hidden(false)
            .git_ignore(true)
            .build();

        for entry in walker.flatten() {
            if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                let path = entry.path();
                let rel_path = path.strip_prefix(root).unwrap_or(path);
                let path_str = rel_path.to_string_lossy().to_string();

                // Apply pattern filter if provided
                if let Some(pat) = pattern {
                    if !path_str.contains(pat) && !glob_matches(pat, &path_str) {
                        continue;
                    }
                }

                files.push(path_str);
            }
        }

        files.sort();
        Ok(files)
    }

    /// Get file contents
    fn get_file(
        &self,
        path: &str,
        start_line: Option<u32>,
        end_line: Option<u32>,
    ) -> Result<String, McpError> {
        let root = self
            .root_path
            .as_ref()
            .ok_or_else(|| McpError::invalid_params("No root path configured", None))?;

        let full_path = root.join(path);

        // Security check: ensure path doesn't escape root
        let canonical = full_path
            .canonicalize()
            .map_err(|e| McpError::invalid_params(format!("Invalid path: {}", e), None))?;

        if !canonical.starts_with(root) {
            return Err(McpError::invalid_params(
                "Path outside of root directory",
                None,
            ));
        }

        let content = std::fs::read_to_string(&canonical)
            .map_err(|e| McpError::internal_error(format!("Failed to read file: {}", e), None))?;

        // Apply line range if specified
        if start_line.is_some() || end_line.is_some() {
            let lines: Vec<&str> = content.lines().collect();
            let start = start_line.unwrap_or(1).saturating_sub(1) as usize;
            let end = end_line.unwrap_or(lines.len() as u32) as usize;
            let end = end.min(lines.len());

            if start >= lines.len() {
                return Ok(String::new());
            }

            let selected: Vec<&str> = lines[start..end].to_vec();
            return Ok(selected.join("\n"));
        }

        Ok(content)
    }

    async fn handle_search_code(&self, args: &Value) -> Result<Value, McpError> {
        let query = args
            .get("query")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing 'query' parameter", None))?;
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;
        let hybrid = args.get("hybrid").and_then(|v| v.as_bool()).unwrap_or(true);

        let results = self.search_code(query, limit, hybrid).await?;

        Ok(json!({
            "count": results.len(),
            "results": results.iter().map(|r| {
                json!({
                    "file": r.file_path,
                    "lines": format!("{}-{}", r.start_line, r.end_line),
                    "score": r.score,
                    "content": r.content,
                    "language": r.language,
                    "symbol_scope": r.symbol_scope,
                })
            }).collect::<Vec<_>>()
        }))
    }

    fn handle_list_files(&self, args: &Value) -> Result<Value, McpError> {
        let pattern = args.get("pattern").and_then(|v| v.as_str());
        let files = self.list_files(pattern)?;

        Ok(json!({
            "count": files.len(),
            "files": files
        }))
    }

    fn handle_get_file(&self, args: &Value) -> Result<String, McpError> {
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing 'path' parameter", None))?;
        let start_line = args
            .get("start_line")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32);
        let end_line = args
            .get("end_line")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32);

        self.get_file(path, start_line, end_line)
    }

    async fn handle_query_structure(&self, args: &Value) -> Result<Value, McpError> {
        let pattern = args
            .get("pattern")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing 'pattern' parameter", None))?;
        let language = args
            .get("language")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing 'language' parameter", None))?;
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;

        let probe = self.probe_search.as_ref().ok_or_else(|| {
            McpError::invalid_params("AST query not available - no root path configured", None)
        })?;

        let matches = probe
            .ast_query(pattern, language, limit)
            .await
            .map_err(|e| McpError::internal_error(format!("AST query failed: {}", e), None))?;

        Ok(json!({
            "count": matches.len(),
            "pattern": pattern,
            "language": language,
            "results": matches.iter().map(|m| {
                json!({
                    "file": m.file,
                    "lines": m.lines,
                    "code": m.code,
                })
            }).collect::<Vec<_>>()
        }))
    }
}

/// Simple glob pattern matching
fn glob_matches(pattern: &str, path: &str) -> bool {
    if pattern.is_empty() {
        return true;
    }

    // Handle extension patterns like "*.rs"
    if pattern.starts_with("*.") && !pattern.contains('/') {
        return path.ends_with(&pattern[1..]);
    }

    // Handle ** wildcards
    if pattern.contains("**") {
        let parts: Vec<&str> = pattern.split("**").collect();
        if parts.len() >= 2 {
            let prefix = parts[0].trim_end_matches('/');
            let suffix = parts.last().unwrap_or(&"").trim_start_matches('/');

            let prefix_ok = prefix.is_empty() || path.starts_with(prefix);
            if !prefix_ok {
                return false;
            }

            if suffix.is_empty() {
                return true;
            } else if suffix.starts_with("*.") {
                return path.ends_with(&suffix[1..]);
            } else {
                return path.contains(suffix) || path.ends_with(suffix);
            }
        }
    }

    path.contains(pattern)
}

impl ServerHandler for McpHandler {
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
                name: "ctx".to_string(),
                title: Some("Code Search".to_string()),
                version: env!("CARGO_PKG_VERSION").to_string(),
                icons: None,
                website_url: None,
            },
            instructions: Some(
                "This server provides core code search and file access tools. \
                 Use search_code to find relevant code snippets, list_files to explore \
                 the project structure, and get_file to read file contents."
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
        // Start tracing span for MCP tool call
        let tracing_ctx = TracingContext::global();
        let span = tracing_ctx.start_trace("mcp_call_tool", SpanKind::McpTool);
        span.set_attribute("tool_name", request.name.to_string());

        let args = request.arguments.unwrap_or_default();
        let args_value: Value = serde_json::to_value(&args)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let result = match request.name.as_ref() {
            "search_code" => match self.handle_search_code(&args_value).await {
                Ok(value) => {
                    span.set_attribute("success", true);
                    if let Some(count) = value.get("count").and_then(|v| v.as_i64()) {
                        span.set_attribute("results_count", count);
                    }
                    span.end_ok();
                    Ok(CallToolResult::success(vec![Content::text(
                        serde_json::to_string_pretty(&value).unwrap_or_default(),
                    )]))
                }
                Err(e) => {
                    span.set_attribute("success", false);
                    span.end_error(&e.to_string());
                    Ok(CallToolResult::error(vec![Content::text(format!(
                        "Error: {}",
                        e
                    ))]))
                }
            },

            "list_files" => match self.handle_list_files(&args_value) {
                Ok(value) => {
                    span.set_attribute("success", true);
                    if let Some(count) = value.get("count").and_then(|v| v.as_i64()) {
                        span.set_attribute("files_count", count);
                    }
                    span.end_ok();
                    Ok(CallToolResult::success(vec![Content::text(
                        serde_json::to_string_pretty(&value).unwrap_or_default(),
                    )]))
                }
                Err(e) => {
                    span.set_attribute("success", false);
                    span.end_error(&e.to_string());
                    Ok(CallToolResult::error(vec![Content::text(format!(
                        "Error: {}",
                        e
                    ))]))
                }
            },

            "get_file" => match self.handle_get_file(&args_value) {
                Ok(content) => {
                    span.set_attribute("success", true);
                    span.set_attribute("content_length", content.len() as i64);
                    span.end_ok();
                    Ok(CallToolResult::success(vec![Content::text(content)]))
                }
                Err(e) => {
                    span.set_attribute("success", false);
                    span.end_error(&e.to_string());
                    Ok(CallToolResult::error(vec![Content::text(format!(
                        "Error: {}",
                        e
                    ))]))
                }
            },

            "query_structure" => match self.handle_query_structure(&args_value).await {
                Ok(value) => {
                    span.set_attribute("success", true);
                    if let Some(count) = value.get("count").and_then(|v| v.as_i64()) {
                        span.set_attribute("results_count", count);
                    }
                    span.end_ok();
                    Ok(CallToolResult::success(vec![Content::text(
                        serde_json::to_string_pretty(&value).unwrap_or_default(),
                    )]))
                }
                Err(e) => {
                    span.set_attribute("success", false);
                    span.end_error(&e.to_string());
                    Ok(CallToolResult::error(vec![Content::text(format!(
                        "Error: {}",
                        e
                    ))]))
                }
            },

            _ => {
                span.set_attribute("success", false);
                span.end_error("Unknown tool");
                Err(McpError::invalid_params(
                    format!("Unknown tool: {}", request.name),
                    None,
                ))
            }
        };

        result
    }
}
