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

use crate::config::Config;
use crate::debug::DebugEngine;
use crate::docgen::DocgenEngine;
use crate::logs::{LogAnalysisEngine, LogParser};
use crate::search::{
    detect_query_intent_heuristic, group_results_by_file, is_probe_available, CollectionType,
    HybridSearch, ProbeSearch, QueryAnalysis, QueryAnalyzer, QueryContext, ReasoningPipeline,
    ResultSynthesizer, SearchEngine, SearchFilter, SearchResult, SearchSynthesis,
};
use crate::symbols::{SymbolIndex, SymbolKind, SymbolQuery};

use super::query::QueryEngine;
use super::session::{SessionAction, SessionManager};

/// MCP Server for ctx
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
            // Note: This creates a new handler for each connection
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

/// Handler for MCP requests
#[derive(Clone)]
struct McpHandler {
    search_engine: Arc<SearchEngine>,
    hybrid_search: Option<Arc<HybridSearch>>,
    query_engine: Option<Arc<QueryEngine>>,
    reasoning_pipeline: Option<Arc<ReasoningPipeline>>,
    debug_engine: Option<Arc<DebugEngine>>,
    log_analysis_engine: Option<Arc<LogAnalysisEngine>>,
    log_parser: Arc<LogParser>,
    session_manager: SessionManager,
    /// Optional index name. When None, searches across all available indexes.
    index_name: Option<String>,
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
        let log_parser = Arc::new(LogParser::default());

        // Create session manager
        let session_manager =
            SessionManager::new(config.sessions.ttl_minutes, config.sessions.max_history);

        // Create QueryEngine, ReasoningPipeline, DebugEngine, and LogAnalysisEngine if chat is configured
        // Note: These are created lazily when index_name is None, or with specific index when provided
        let (query_engine, reasoning_pipeline, debug_engine, log_analysis_engine) =
            if config.is_chat_configured() {
                let chat_config = config.chat.clone().unwrap();

                // For engines that require an index name, use "default" as placeholder
                // The actual search will use discover_indexes() when index_name is None
                let effective_index = index_name.clone().unwrap_or_else(|| "default".to_string());

                let query = Some(Arc::new(QueryEngine::new(
                    chat_config.clone(),
                    search_engine.clone(),
                    effective_index.clone(),
                )?));
                let reasoning = Some(Arc::new(ReasoningPipeline::new(
                    chat_config.clone(),
                    config.reasoning.clone(),
                    search_engine.clone(),
                    effective_index.clone(),
                )?));
                let debug = Some(Arc::new(DebugEngine::new(
                    chat_config.clone(),
                    search_engine.clone(),
                    effective_index.clone(),
                )?));

                // For log analysis, use all indexes when none specified
                let log_indexes = if let Some(ref idx) = index_name {
                    vec![idx.clone()]
                } else {
                    // Will be populated dynamically during analysis
                    vec![]
                };
                let log_analysis = Some(Arc::new(LogAnalysisEngine::new(
                    chat_config,
                    search_engine.clone(),
                    log_indexes,
                )?));
                (query, reasoning, debug, log_analysis)
            } else {
                (None, None, None, None)
            };

        // Create HybridSearch if probe is available and root_path is set
        let hybrid_search = if let (true, Some(path)) = (config.probe.enabled, root_path.as_ref()) {
            let rrf_k = config.probe.rrf_k;
            Some(Arc::new(HybridSearch::with_rrf_k(path, rrf_k)))
        } else {
            None
        };

        Ok(Self {
            search_engine,
            hybrid_search,
            query_engine,
            reasoning_pipeline,
            debug_engine,
            log_analysis_engine,
            log_parser,
            session_manager,
            index_name,
            config,
            root_path,
        })
    }

    /// Get all index names to search. If a specific index is configured, returns that.
    /// Otherwise, discovers all available code indexes.
    async fn get_search_indexes(&self) -> Result<Vec<String>, McpError> {
        match &self.index_name {
            Some(name) => Ok(vec![name.clone()]),
            None => self.search_engine.discover_indexes().await.map_err(|e| {
                McpError::internal_error(format!("Failed to discover indexes: {}", e), None)
            }),
        }
    }

    /// Get a single index name for operations that work best with one index.
    /// Priority: 1) explicit index from args, 2) server's configured index, 3) first discovered index.
    /// Returns an error only if no indexes are available at all.
    async fn get_single_index_or_discover(&self, args: &Value) -> Result<String, McpError> {
        // First, check if an explicit index was provided in the args
        if let Some(index) = args.get("index").and_then(|v| v.as_str()) {
            return Ok(index.to_string());
        }

        // Second, use the server's configured index if available
        if let Some(ref name) = self.index_name {
            return Ok(name.clone());
        }

        // Third, discover available indexes and use the first one
        let indexes = self.search_engine.discover_indexes().await.map_err(|e| {
            McpError::internal_error(format!("Failed to discover indexes: {}", e), None)
        })?;

        indexes.into_iter().next().ok_or_else(|| {
            McpError::invalid_params(
                "No indexes available. Index a codebase first with 'ctx index <path>'.",
                None,
            )
        })
    }

    /// Resolve a file path. If the path is relative and root_path is set, resolve against root_path.
    /// If the path is absolute, return it as-is.
    /// If the path is relative and no root_path is set, return an error.
    fn resolve_file_path(&self, path: &str) -> Result<String, McpError> {
        let path_obj = std::path::Path::new(path);

        if path_obj.is_absolute() {
            return Ok(path.to_string());
        }

        // Path is relative - try to resolve against root_path
        if let Some(ref root) = self.root_path {
            // Strip leading ./ if present
            let clean = path.strip_prefix("./").unwrap_or(path);
            let resolved = root.join(clean);
            Ok(resolved.to_string_lossy().to_string())
        } else {
            Err(McpError::invalid_params(
                format!(
                    "Path must be absolute. Got relative path: '{}'. \
                     Either use absolute paths like /Users/name/project/src/file.rs, \
                     or start the server with --root <path> to resolve relative paths.",
                    path
                ),
                None,
            ))
        }
    }

    fn create_tools(
        has_query_engine: bool,
        has_debug_engine: bool,
        has_log_analysis: bool,
    ) -> Vec<Tool> {
        let mut tools = vec![
            Tool {
                name: Cow::Borrowed("search_code"),
                title: Some("Search Code".to_string()),
                description: Some(Cow::Borrowed(
                    "Search the indexed codebase using semantic similarity. Returns relevant code chunks with file paths and line numbers. Supports session tracking for multi-turn debugging workflows. Supports hybrid search combining semantic and lexical (BM25) when probe is available.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "query": {
                            "type": "string",
                            "description": "The search query - describe what you're looking for"
                        },
                        "limit": {
                            "type": "number",
                            "description": "Maximum number of results to return (default: 10)"
                        },
                        "hybrid": {
                            "type": "boolean",
                            "description": "Enable hybrid search combining semantic (embedding) and lexical (BM25) search using probe. Results are merged using RRF. Requires probe binary to be available."
                        },
                        "session_id": {
                            "type": "string",
                            "description": "Optional session ID for tracking context across multiple tool calls. Enables remembering what was searched and found."
                        },
                        "focus_session_files": {
                            "type": "boolean",
                            "description": "When true, prioritize results from files previously found relevant in this session. Falls back to all files if no matches. Requires session_id."
                        },
                        "content_types": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Filter by content types: 'code', 'test', 'docs', 'config', 'generated', 'data'. If not specified, uses LLM-assisted query analysis to determine optimal types."
                        },
                        "exclude_content_types": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Content types to exclude from results (e.g., ['generated', 'data'])"
                        },
                        "languages": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Filter by programming languages (e.g., ['rust', 'python'])"
                        },
                        "file_patterns": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Include files matching these glob patterns (e.g., ['src/**/*.rs'])"
                        },
                        "exclude_patterns": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Exclude files matching these glob patterns (e.g., ['**/test/**', '**/*_test.rs'])"
                        },
                        "include_file_groups": {
                            "type": "boolean",
                            "description": "Include file_groups in response which clusters results by file with aggregated metadata"
                        },
                        "include_synthesis": {
                            "type": "boolean",
                            "description": "Include LLM-generated synthesis of results with summary, key findings, and suggested searches (default: false)"
                        },
                        "terse": {
                            "type": "boolean",
                            "description": "When include_synthesis is true, return terse synthesis with one-sentence answer, key bullet points (max 5), and source references only (default: false)"
                        },
                        "include_images": {
                            "type": "boolean",
                            "description": "Include image_path in results for PDF pages that have rendered images (default: false)"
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
                name: Cow::Borrowed("get_file"),
                title: Some("Get File".to_string()),
                description: Some(Cow::Borrowed(
                    "Get file content by path. Supports optional line range for reading specific portions of large files. \
                     IMPORTANT: Use absolute paths only (e.g., /Users/name/project/src/file.rs). Relative paths will fail."
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "Absolute file path to read (e.g., /Users/name/project/src/file.rs)"
                        },
                        "start_line": {
                            "type": "integer",
                            "description": "Optional 1-based start line (inclusive). Omit to start from beginning."
                        },
                        "end_line": {
                            "type": "integer",
                            "description": "Optional 1-based end line (inclusive). Omit to read to end of file."
                        },
                        "session_id": {
                            "type": "string",
                            "description": "Optional session ID for tracking context across multiple tool calls."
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
                name: Cow::Borrowed("list_files"),
                title: Some("List Files".to_string()),
                description: Some(Cow::Borrowed(
                    "List all indexed files, optionally filtered by a glob pattern.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "pattern": {
                            "type": "string",
                            "description": "Optional glob pattern to filter files (e.g., '*.rs', '**/test/**')"
                        }
                    }
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
            Tool {
                name: Cow::Borrowed("list_indexes"),
                title: Some("List Indexes".to_string()),
                description: Some(Cow::Borrowed(
                    "List all available indexed collections (code and log indexes).",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "type": {
                            "type": "string",
                            "enum": ["code", "logs"],
                            "description": "Optional filter by collection type"
                        }
                    }
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            },
        ];

        if has_query_engine {
            tools.push(Tool {
                name: Cow::Borrowed("ask_codebase"),
                title: Some("Ask Codebase".to_string()),
                description: Some(Cow::Borrowed(
                    "Ask a natural language question about the codebase and receive a synthesized answer with reasoning and code references. Uses an internal LLM to search and analyze the code.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "question": {
                            "type": "string",
                            "description": "The question to ask about the codebase"
                        },
                        "hyde": {
                            "type": "boolean",
                            "description": "Enable HyDE (Hypothetical Document Embeddings) for improved retrieval (default: false)"
                        },
                        "expand": {
                            "type": "boolean",
                            "description": "Enable sub-question generation for complex queries (default: false)"
                        },
                        "use_reasoning_pipeline": {
                            "type": "boolean",
                            "description": "Use the direct reasoning pipeline instead of tool-based search (default: false)"
                        },
                        "session_id": {
                            "type": "string",
                            "description": "Optional session ID for tracking context across multiple tool calls. Session history influences search and provides context to the LLM."
                        },
                        "terse": {
                            "type": "boolean",
                            "description": "Return terse answer with one-sentence response, key bullet points (max 5), and file references only (default: false)"
                        }
                    },
                    "required": ["question"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            });
        }

        if has_debug_engine {
            tools.push(Tool {
                name: Cow::Borrowed("debug_issue"),
                title: Some("Debug Issue".to_string()),
                description: Some(Cow::Borrowed(
                    "Analyze an error message, stack trace, or symptom description to identify likely root causes in the codebase. Provides structured analysis with likely causes, relevant code references, and investigation steps.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "description": {
                            "type": "string",
                            "description": "Description of the issue or symptom (e.g., 'users getting 401 after login')"
                        },
                        "error_text": {
                            "type": "string",
                            "description": "Optional raw error message, stack trace, or compiler output to analyze"
                        },
                        "session_id": {
                            "type": "string",
                            "description": "Optional session ID for tracking debugging context. Maintains history of what was tried, failures encountered, and insights gathered."
                        }
                    },
                    "required": ["description"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            });
        }

        if has_log_analysis {
            tools.push(Tool {
                name: Cow::Borrowed("analyze_logs"),
                title: Some("Analyze Logs".to_string()),
                description: Some(Cow::Borrowed(
                    "Analyze log content to identify root causes across services. Parses logs, correlates events, and searches indexed codebases for relevant source code.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "log_content": {
                            "type": "string",
                            "description": "The log content to analyze (multiple lines supported)"
                        },
                        "indexes": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Optional list of codebase indexes to search"
                        },
                        "all_indexes": {
                            "type": "boolean",
                            "description": "If true, auto-discover and search all available indexes"
                        }
                    },
                    "required": ["log_content"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            });

            tools.push(Tool {
                name: Cow::Borrowed("search_logs"),
                title: Some("Search Logs".to_string()),
                description: Some(Cow::Borrowed(
                    "Parse and search through log content. Extracts structured information like timestamps, levels, and messages.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "log_content": {
                            "type": "string",
                            "description": "The log content to search"
                        },
                        "level": {
                            "type": "string",
                            "enum": ["TRACE", "DEBUG", "INFO", "WARN", "ERROR", "FATAL"],
                            "description": "Filter by minimum log level"
                        },
                        "query": {
                            "type": "string",
                            "description": "Optional text to search for in log messages"
                        },
                        "limit": {
                            "type": "number",
                            "description": "Maximum number of entries to return (default: 50)"
                        }
                    },
                    "required": ["log_content"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            });
        }

        // Add web search tools if chat is configured
        if has_query_engine {
            tools.push(Tool {
                name: Cow::Borrowed("web_search"),
                title: Some("Web Search".to_string()),
                description: Some(Cow::Borrowed(
                    "Search the web using SearXNG and synthesize an answer from the results. Can optionally include local code index results. Note: streaming is disabled in MCP for efficiency.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "query": {
                            "type": "string",
                            "description": "The search query"
                        },
                        "include_code_index": {
                            "type": "boolean",
                            "description": "Include local code index in search results (default: false)"
                        },
                        "session_id": {
                            "type": "string",
                            "description": "Optional session ID for tracking context across web searches. Tracks queries, discovered URLs, and key findings."
                        },
                        "terse": {
                            "type": "boolean",
                            "description": "Return terse synthesis with one-sentence answer, key bullet points (max 5), and source references only (default: false)"
                        }
                    },
                    "required": ["query"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            });

            tools.push(Tool {
                name: Cow::Borrowed("web_research"),
                title: Some("Web Research".to_string()),
                description: Some(Cow::Borrowed(
                    "Conduct comprehensive research on a topic using multiple web searches. Generates a structured research report.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "topic": {
                            "type": "string",
                            "description": "The research topic"
                        },
                        "include_code_index": {
                            "type": "boolean",
                            "description": "Include local code index in research (default: false)"
                        },
                        "session_id": {
                            "type": "string",
                            "description": "Optional session ID for tracking research context. Tracks queries, discovered URLs, and key findings across research iterations."
                        },
                        "terse": {
                            "type": "boolean",
                            "description": "Return terse research report with concise summary and bullet points (default: false)"
                        }
                    },
                    "required": ["topic"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            });
        }

        // Add documentation tools (always available)
        tools.push(Tool {
            name: Cow::Borrowed("index_docs"),
            title: Some("Index Documentation".to_string()),
            description: Some(Cow::Borrowed(
                "Index documentation from a local directory path or URL. Supports llms.txt, sitemap.xml, and direct crawling for URLs.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "source": {
                        "type": "string",
                        "description": "Local directory path or URL to documentation (e.g., '/path/to/docs' or 'https://docs.example.com')"
                    },
                    "name": {
                        "type": "string",
                        "description": "Name for the documentation collection (defaults to domain name for URLs or directory name for local paths)"
                    },
                    "force": {
                        "type": "boolean",
                        "description": "Force re-index even if collection already exists (default: false)"
                    },
                    "max_pages": {
                        "type": "integer",
                        "description": "Maximum pages to crawl for URL mode (default: 500)"
                    }
                },
                "required": ["source"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        tools.push(Tool {
            name: Cow::Borrowed("search_docs"),
            title: Some("Search Documentation".to_string()),
            description: Some(Cow::Borrowed(
                "Search indexed documentation using semantic similarity. Can search a specific collection or all documentation.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "The search query"
                    },
                    "collection": {
                        "type": "string",
                        "description": "Documentation collection to search (searches all if not specified)"
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum number of results to return (default: 10)"
                    }
                },
                "required": ["query"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        tools.push(Tool {
            name: Cow::Borrowed("list_docs"),
            title: Some("List Documentation Collections".to_string()),
            description: Some(Cow::Borrowed("List all indexed documentation collections.")),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {}
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        // Add generate_docs tool if chat is configured
        if has_query_engine {
            tools.push(Tool {
                name: Cow::Borrowed("generate_docs"),
                title: Some("Generate Documentation".to_string()),
                description: Some(Cow::Borrowed(
                    "Generate mdbook-compatible documentation for the indexed codebase using AI. Analyzes code structure and produces comprehensive documentation sections.",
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
            });
        }

        // Add find_symbol tool (always available for indexed codebases)
        tools.push(Tool {
            name: Cow::Borrowed("find_symbol"),
            title: Some("Find Symbol".to_string()),
            description: Some(Cow::Borrowed(
                "Search for code symbols (functions, methods, classes, structs, traits, etc.) by name. Returns symbol definitions with file paths, line numbers, and signatures. Supports session tracking.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "Symbol name to search for (supports partial matching)"
                    },
                    "kind": {
                        "type": "string",
                        "enum": ["function", "method", "class", "struct", "trait", "interface", "type", "constant", "variable", "module", "enum", "field"],
                        "description": "Filter by symbol kind"
                    },
                    "file": {
                        "type": "string",
                        "description": "Filter to symbols in a specific file path"
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum number of results to return (default: 20)"
                    },
                    "index": {
                        "type": "string",
                        "description": "Optional index name to search in. If not provided, uses the first available index."
                    },
                    "session_id": {
                        "type": "string",
                        "description": "Optional session ID for tracking discovered symbols across multiple tool calls."
                    }
                },
                "required": ["name"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        // Add call_graph tool (Phase 2: call graph analysis)
        tools.push(Tool {
            name: Cow::Borrowed("call_graph"),
            title: Some("Call Graph".to_string()),
            description: Some(Cow::Borrowed(
                "Analyze call relationships for a function or method. Find what calls it (callers) or what it calls (callees), with configurable depth for call chain traversal. Supports session tracking.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "symbol": {
                        "type": "string",
                        "description": "Function or method name to analyze"
                    },
                    "direction": {
                        "type": "string",
                        "enum": ["callers", "callees", "both"],
                        "description": "Direction of call graph traversal: 'callers' (what calls this), 'callees' (what this calls), or 'both'"
                    },
                    "depth": {
                        "type": "integer",
                        "description": "Maximum depth to traverse in the call chain (default: 1)"
                    },
                    "index": {
                        "type": "string",
                        "description": "Optional index name to search in. If not provided, uses the first available index."
                    },
                    "session_id": {
                        "type": "string",
                        "description": "Optional session ID for tracking discovered symbols and call chains across tool calls."
                    }
                },
                "required": ["symbol", "direction"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        // Add find_references tool
        tools.push(Tool {
            name: Cow::Borrowed("find_references"),
            title: Some("Find References".to_string()),
            description: Some(Cow::Borrowed(
                "Find all references to a symbol (where it's used in the codebase). Returns locations where the symbol is called or used.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "symbol": {
                        "type": "string",
                        "description": "Symbol name to find references of"
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum number of results to return (default: 50)"
                    },
                    "index": {
                        "type": "string",
                        "description": "Optional index name to search in. If not provided, uses the first available index."
                    },
                    "session_id": {
                        "type": "string",
                        "description": "Optional session ID for tracking discovered files and symbols."
                    }
                },
                "required": ["symbol"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        // Add find_definition tool
        tools.push(Tool {
            name: Cow::Borrowed("find_definition"),
            title: Some("Find Definition".to_string()),
            description: Some(Cow::Borrowed(
                "Find the definition of a symbol. Returns the exact location where the symbol is defined with file path, line numbers, and signature.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "symbol": {
                        "type": "string",
                        "description": "Symbol name to find definition of"
                    },
                    "index": {
                        "type": "string",
                        "description": "Optional index name to search in. If not provided, uses the first available index."
                    },
                    "session_id": {
                        "type": "string",
                        "description": "Optional session ID for tracking discovered symbols and files."
                    }
                },
                "required": ["symbol"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        // Add find_implementations tool
        tools.push(Tool {
            name: Cow::Borrowed("find_implementations"),
            title: Some("Find Implementations".to_string()),
            description: Some(Cow::Borrowed(
                "Find implementations of a trait or interface. Returns all types that implement the specified trait.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "trait_name": {
                        "type": "string",
                        "description": "Trait or interface name to find implementations of"
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum number of results to return (default: 50)"
                    },
                    "index": {
                        "type": "string",
                        "description": "Optional index name to search in. If not provided, uses the first available index."
                    },
                    "session_id": {
                        "type": "string",
                        "description": "Optional session ID for tracking discovered implementations."
                    }
                },
                "required": ["trait_name"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        // Add impact_analysis tool
        tools.push(Tool {
            name: Cow::Borrowed("impact_analysis"),
            title: Some("Impact Analysis".to_string()),
            description: Some(Cow::Borrowed(
                "Analyze the impact of changes to a symbol. Returns direct callers, transitive callers, affected files, and an impact score.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "symbol": {
                        "type": "string",
                        "description": "Symbol name to analyze impact for"
                    },
                    "depth": {
                        "type": "integer",
                        "description": "Maximum depth of call chain to analyze (default: 3)"
                    },
                    "index": {
                        "type": "string",
                        "description": "Optional index name to search in. If not provided, uses the first available index."
                    },
                    "session_id": {
                        "type": "string",
                        "description": "Optional session ID for tracking impact analysis across related symbols."
                    }
                },
                "required": ["symbol"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        // Add diff_analyze tool (Phase 3: Git integration)
        tools.push(Tool {
            name: Cow::Borrowed("diff_analyze"),
            title: Some("Analyze Git Diff".to_string()),
            description: Some(Cow::Borrowed(
                "Analyze git diff to find changed files and their impact on the codebase. Returns changed files with additions/deletions and optional code impact analysis.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "range": {
                        "type": "string",
                        "description": "Git range to analyze (e.g., 'HEAD~5..HEAD', 'main..feature')"
                    },
                    "include_impact": {
                        "type": "boolean",
                        "description": "Include code impact analysis using symbol index (default: true)"
                    },
                    "index": {
                        "type": "string",
                        "description": "Optional index name to use for impact analysis. If not provided, uses the first available index."
                    }
                },
                "required": ["range"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        // Add blame_search tool (Phase 3: Git integration)
        tools.push(Tool {
            name: Cow::Borrowed("blame_search"),
            title: Some("Search Git Blame".to_string()),
            description: Some(Cow::Borrowed(
                "Search git blame history for commits matching a query. Finds commits by message, author, or SHA in specified files.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Search query (matches commit message, author, or SHA)"
                    },
                    "files": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Files to search (searches recent files if not specified)"
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum number of results (default: 20)"
                    }
                },
                "required": ["query"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        // Add change_impact tool (Phase 3: Git integration)
        tools.push(Tool {
            name: Cow::Borrowed("change_impact"),
            title: Some("File Change Impact".to_string()),
            description: Some(Cow::Borrowed(
                "Analyze the impact of changes to a specific file. Returns symbols defined in the file, callers, and dependent files.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "file": {
                        "type": "string",
                        "description": "File path to analyze (relative to repository root)"
                    },
                    "index": {
                        "type": "string",
                        "description": "Optional index name to use for impact analysis. If not provided, uses the first available index."
                    }
                },
                "required": ["file"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        // Add type_hierarchy tool (Phase 4: Type Hierarchy Navigation)
        tools.push(Tool {
            name: Cow::Borrowed("type_hierarchy"),
            title: Some("Type Hierarchy".to_string()),
            description: Some(Cow::Borrowed(
                "Navigate type hierarchy to find supertypes (traits, base classes) and subtypes (implementations, subclasses) for a given type.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "type_name": {
                        "type": "string",
                        "description": "Type name to analyze hierarchy for"
                    },
                    "direction": {
                        "type": "string",
                        "enum": ["supertypes", "subtypes", "both"],
                        "description": "Direction to traverse (default: both)"
                    },
                    "depth": {
                        "type": "integer",
                        "description": "Maximum depth to traverse (default: 3)"
                    },
                    "index": {
                        "type": "string",
                        "description": "Optional index name to search in. If not provided, uses the first available index."
                    }
                },
                "required": ["type_name"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        // Add find_type_implementations tool (Phase 4: Type Hierarchy Navigation)
        tools.push(Tool {
            name: Cow::Borrowed("find_type_implementations"),
            title: Some("Find Type Implementations".to_string()),
            description: Some(Cow::Borrowed(
                "Find type implementations matching a pattern (e.g., 'impl From', 'impl Iterator for'). Useful for finding trait implementations across the codebase.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "pattern": {
                        "type": "string",
                        "description": "Pattern to match (e.g., 'impl From', 'impl Iterator')"
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum number of results (default: 50)"
                    },
                    "index": {
                        "type": "string",
                        "description": "Optional index name to search in. If not provided, uses the first available index."
                    }
                },
                "required": ["pattern"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        // Add find_generic_instantiations tool (Phase 4: Type Hierarchy Navigation)
        tools.push(Tool {
            name: Cow::Borrowed("find_generic_instantiations"),
            title: Some("Find Generic Instantiations".to_string()),
            description: Some(Cow::Borrowed(
                "Find instantiations of a generic type across the codebase. For example, find all uses of Vec<T>, HashMap<K, V>, or Option<T> with concrete types.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "generic_type": {
                        "type": "string",
                        "description": "Generic type name (e.g., 'Vec', 'HashMap', 'Option')"
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum number of results (default: 50)"
                    },
                    "index": {
                        "type": "string",
                        "description": "Optional index name to search in. If not provided, uses the first available index."
                    }
                },
                "required": ["generic_type"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        // Add session management tools (Phase 5: Session Memory)
        tools.push(Tool {
            name: Cow::Borrowed("get_session_summary"),
            title: Some("Get Session Summary".to_string()),
            description: Some(Cow::Borrowed(
                "Get a summary of the current debugging/exploration session. Returns search history, discovered symbols, relevant files, tried approaches, and failed attempts. Use this to understand context from previous tool calls.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "session_id": {
                        "type": "string",
                        "description": "Session ID to get summary for (required)"
                    }
                },
                "required": ["session_id"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        tools.push(Tool {
            name: Cow::Borrowed("clear_session"),
            title: Some("Clear Session".to_string()),
            description: Some(Cow::Borrowed(
                "Clear a session's context, resetting search history, discovered symbols, and all accumulated context. Use when starting fresh on a new problem.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "session_id": {
                        "type": "string",
                        "description": "Session ID to clear"
                    }
                },
                "required": ["session_id"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        tools.push(Tool {
            name: Cow::Borrowed("record_attempt"),
            title: Some("Record Attempt".to_string()),
            description: Some(Cow::Borrowed(
                "Record an approach that was tried during debugging. This helps track what has been attempted and avoid repeating failed approaches. Include whether it succeeded or failed, and any alternatives to try.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "session_id": {
                        "type": "string",
                        "description": "Session ID to record attempt in"
                    },
                    "description": {
                        "type": "string",
                        "description": "Description of the approach that was tried"
                    },
                    "success": {
                        "type": "boolean",
                        "description": "Whether the approach was successful"
                    },
                    "outcome": {
                        "type": "string",
                        "description": "What happened when this was tried"
                    },
                    "failure_reason": {
                        "type": "string",
                        "description": "If failed, why it didn't work"
                    },
                    "alternatives": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Alternative approaches to consider"
                    },
                    "related_files": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Files related to this attempt"
                    },
                    "related_symbols": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Symbols related to this attempt"
                    }
                },
                "required": ["session_id", "description"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        tools.push(Tool {
            name: Cow::Borrowed("add_session_insight"),
            title: Some("Add Session Insight".to_string()),
            description: Some(Cow::Borrowed(
                "Add a key insight or finding to the session context. Insights are preserved and shown in future session summaries to help track important discoveries.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "session_id": {
                        "type": "string",
                        "description": "Session ID to add insight to"
                    },
                    "insight": {
                        "type": "string",
                        "description": "The insight or finding to record"
                    }
                },
                "required": ["session_id", "insight"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        tools.push(Tool {
            name: Cow::Borrowed("set_session_problem"),
            title: Some("Set Session Problem".to_string()),
            description: Some(Cow::Borrowed(
                "Set or update the problem statement for a debugging session. This provides context for all subsequent tool calls and helps maintain focus on the original issue.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {
                    "session_id": {
                        "type": "string",
                        "description": "Session ID to set problem for"
                    },
                    "problem": {
                        "type": "string",
                        "description": "Description of the problem being investigated"
                    },
                    "hypothesis": {
                        "type": "string",
                        "description": "Current hypothesis about the root cause"
                    }
                },
                "required": ["session_id", "problem"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        tools.push(Tool {
            name: Cow::Borrowed("list_sessions"),
            title: Some("List Sessions".to_string()),
            description: Some(Cow::Borrowed(
                "List all active debugging/exploration sessions. Shows session IDs, creation times, and summary statistics.",
            )),
            input_schema: Arc::new(create_schema(json!({
                "type": "object",
                "properties": {}
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        // Add query_structure tool for AST pattern matching (requires probe)
        if is_probe_available() {
            tools.push(Tool {
                name: Cow::Borrowed("query_structure"),
                title: Some("Query Code Structure".to_string()),
                description: Some(Cow::Borrowed(
                    "Search for code patterns using AST (Abstract Syntax Tree) queries. \
                     Use tree-sitter query patterns to find specific code structures like function definitions, \
                     call expressions, imports, class definitions, etc. More precise than text search for structural patterns.",
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "pattern": {
                            "type": "string",
                            "description": "Tree-sitter query pattern (e.g., '(function_item name: (identifier) @name)' for Rust functions)"
                        },
                        "language": {
                            "type": "string",
                            "enum": ["rust", "python", "typescript", "javascript", "go", "java", "c", "cpp"],
                            "description": "Programming language for the query"
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Maximum number of results (default: 20)"
                        },
                        "find_type": {
                            "type": "string",
                            "enum": ["functions", "types", "calls"],
                            "description": "Convenience shortcut: use preset patterns instead of custom pattern"
                        },
                        "name_pattern": {
                            "type": "string",
                            "description": "When using find_type, filter by name pattern (regex supported)"
                        }
                    },
                    "required": ["language"]
                }))),
                output_schema: None,
                annotations: None,
                icons: None,
                meta: None,
            });
        }

        tools
    }

    /// Extract session_id from tool arguments and update session with search action
    fn record_search_in_session(
        &self,
        args: &Value,
        tool_name: &str,
        result_count: usize,
        findings: Option<String>,
    ) {
        if let Some(session_id) = args.get("session_id").and_then(|v| v.as_str()) {
            let query = args
                .get("query")
                .or_else(|| args.get("name"))
                .or_else(|| args.get("symbol"))
                .or_else(|| args.get("question"))
                .and_then(|v| v.as_str())
                .unwrap_or("unknown");

            self.session_manager.update(
                session_id,
                SessionAction::RecordSearch {
                    query: query.to_string(),
                    tool: tool_name.to_string(),
                    result_count,
                    findings_summary: findings,
                },
            );
        }
    }

    /// Extract discovered symbols from results and add to session
    fn add_symbols_to_session(&self, args: &Value, symbols: Vec<String>) {
        if let Some(session_id) = args.get("session_id").and_then(|v| v.as_str()) {
            if !symbols.is_empty() {
                self.session_manager
                    .update(session_id, SessionAction::AddSymbols(symbols));
            }
        }
    }

    /// Extract discovered files from results and add to session
    fn add_files_to_session(&self, args: &Value, files: Vec<String>) {
        if let Some(session_id) = args.get("session_id").and_then(|v| v.as_str()) {
            if !files.is_empty() {
                self.session_manager
                    .update(session_id, SessionAction::AddFiles(files));
            }
        }
    }

    /// Boost search results based on session context (Phase 5: Session-Aware Search)
    ///
    /// Results from files that were previously found relevant in the session get a score boost.
    /// Results containing previously discovered symbols also get boosted.
    fn boost_results_with_session(
        &self,
        results: Vec<SearchResult>,
        session_id: &str,
        focus_session_files: bool,
    ) -> Vec<SearchResult> {
        let session = match self.session_manager.get(session_id) {
            Some(s) => s,
            None => return results, // No session context, return as-is
        };

        // If focusing on session files and we have relevant files, filter first
        let working_results: Vec<SearchResult> =
            if focus_session_files && !session.relevant_files.is_empty() {
                let filtered: Vec<SearchResult> = results
                    .into_iter()
                    .filter(|r| session.relevant_files.contains(&r.file_path))
                    .collect();

                // If filtering resulted in no results, return empty to let caller retry
                if filtered.is_empty() {
                    return vec![];
                }
                filtered
            } else {
                results
            };

        // Boost results based on session context
        let mut boosted: Vec<(SearchResult, f32)> = working_results
            .into_iter()
            .map(|mut r| {
                let mut boost = 0.0_f32;

                // Boost if file was previously relevant
                if session.relevant_files.contains(&r.file_path) {
                    boost += 0.15; // 15% boost for relevant files
                }

                // Boost if content contains discovered symbols
                for symbol in &session.discovered_symbols {
                    if r.content.contains(symbol.as_str()) {
                        boost += 0.05; // 5% boost per matching symbol (up to a point)
                        if boost > 0.3 {
                            break; // Cap total boost
                        }
                    }
                }

                // Apply boost (multiplicative)
                r.score *= 1.0 + boost;

                (r, boost)
            })
            .collect();

        // Re-sort by boosted score
        boosted.sort_by(|a, b| {
            b.0.score
                .partial_cmp(&a.0.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        boosted.into_iter().map(|(r, _)| r).collect()
    }

    async fn handle_search_code(&self, args: &Value) -> Result<Value, McpError> {
        let query = args
            .get("query")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: query", None))?;

        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;
        let focus_session_files = args
            .get("focus_session_files")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let include_file_groups = args
            .get("include_file_groups")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let include_synthesis = args
            .get("include_synthesis")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let include_images = args
            .get("include_images")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        // Hybrid search: explicit parameter or config default
        let use_hybrid = args
            .get("hybrid")
            .and_then(|v| v.as_bool())
            .unwrap_or(self.config.probe.hybrid_default);

        // Parse explicit filter parameters
        let explicit_content_types: Option<Vec<String>> = args
            .get("content_types")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            });

        let exclude_content_types: Option<Vec<String>> = args
            .get("exclude_content_types")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            });

        let languages: Option<Vec<String>> =
            args.get("languages").and_then(|v| v.as_array()).map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            });

        let file_patterns: Option<Vec<String>> = args
            .get("file_patterns")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            });

        let exclude_patterns: Option<Vec<String>> = args
            .get("exclude_patterns")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            });

        // Determine query analysis - use LLM if available, otherwise heuristics
        let query_analysis: Option<QueryAnalysis> = if explicit_content_types.is_none() {
            // Try LLM analysis if chat is configured
            if let Some(ref chat_config) = self.config.chat {
                match QueryAnalyzer::new(chat_config) {
                    Ok(analyzer) => match analyzer.analyze(query).await {
                        Ok(analysis) => Some(analysis),
                        Err(e) => {
                            tracing::warn!("LLM query analysis failed, using heuristics: {}", e);
                            Some(detect_query_intent_heuristic(query))
                        }
                    },
                    Err(_) => Some(detect_query_intent_heuristic(query)),
                }
            } else {
                Some(detect_query_intent_heuristic(query))
            }
        } else {
            None // User provided explicit filters, no need for analysis
        };

        // Build search filter
        let filter = SearchFilter {
            content_types: explicit_content_types
                .or_else(|| query_analysis.as_ref().map(|a| a.content_types.clone())),
            exclude_content_types: exclude_content_types.or_else(|| {
                // Always exclude generated unless explicitly included
                Some(vec!["generated".to_string()])
            }),
            languages,
            file_patterns,
            exclude_patterns,
        };

        // Use code search context for automatic query transformation
        let context = QueryContext::for_code_search();

        // Request more results if we're going to filter by session files
        let search_limit = if focus_session_files {
            limit * 3
        } else {
            limit
        };

        // Get indexes to search (specific one or all available)
        let indexes = self.get_search_indexes().await?;

        // Determine search mode info for response
        let search_mode = if use_hybrid && self.hybrid_search.is_some() {
            "hybrid"
        } else {
            "semantic"
        };

        let mut results = if indexes.len() == 1 {
            // Single index search
            if use_hybrid {
                // Try hybrid search if available
                if let Some(ref hybrid) = self.hybrid_search {
                    if hybrid.is_lexical_available() {
                        // Use hybrid search with RRF merge
                        hybrid
                            .hybrid_search(
                                &self.search_engine,
                                &indexes[0],
                                query,
                                search_limit,
                                &context,
                                &filter,
                            )
                            .await
                            .map_err(|e| McpError::internal_error(e.to_string(), None))?
                    } else {
                        // Probe not available, fall back to semantic
                        tracing::debug!(
                            "Hybrid search requested but probe not available, using semantic"
                        );
                        self.search_engine
                            .search_with_filters(
                                &indexes[0],
                                query,
                                search_limit,
                                &context,
                                &filter,
                            )
                            .await
                            .map_err(|e| McpError::internal_error(e.to_string(), None))?
                    }
                } else {
                    // No hybrid engine, use semantic
                    self.search_engine
                        .search_with_filters(&indexes[0], query, search_limit, &context, &filter)
                        .await
                        .map_err(|e| McpError::internal_error(e.to_string(), None))?
                }
            } else {
                // Regular semantic search
                self.search_engine
                    .search_with_filters(&indexes[0], query, search_limit, &context, &filter)
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?
            }
        } else {
            // Multiple indexes - use multi-search and convert results
            // Note: multi-search doesn't support hybrid or filters yet, so we filter post-hoc
            let multi_results = self
                .search_engine
                .search_multi_with_context(&indexes, query, search_limit, &context)
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            let results: Vec<SearchResult> =
                multi_results.into_iter().map(|mr| mr.result).collect();
            // Apply content type filtering post-hoc for multi-index search
            results
                .into_iter()
                .filter(|r| {
                    // Check content type inclusion
                    if let Some(ref types) = filter.content_types {
                        let result_type = r.content_type.as_deref().unwrap_or("code");
                        if !types.iter().any(|t| t == result_type) {
                            return false;
                        }
                    }
                    // Check content type exclusion
                    if let Some(ref exclude) = filter.exclude_content_types {
                        let result_type = r.content_type.as_deref().unwrap_or("code");
                        if exclude.iter().any(|t| t == result_type) {
                            return false;
                        }
                    }
                    filter.matches_result(r)
                })
                .collect()
        };

        // Apply session-aware boosting if session_id is provided (Phase 5)
        if let Some(session_id) = args.get("session_id").and_then(|v| v.as_str()) {
            results = self.boost_results_with_session(results, session_id, focus_session_files);

            // If focus_session_files resulted in no results, retry without focus
            if results.is_empty() && focus_session_files {
                results = if indexes.len() == 1 {
                    self.search_engine
                        .search_with_filters(&indexes[0], query, limit, &context, &filter)
                        .await
                        .map_err(|e| McpError::internal_error(e.to_string(), None))?
                } else {
                    let multi_results = self
                        .search_engine
                        .search_multi_with_context(&indexes, query, limit, &context)
                        .await
                        .map_err(|e| McpError::internal_error(e.to_string(), None))?;
                    multi_results.into_iter().map(|mr| mr.result).collect()
                };
                results = self.boost_results_with_session(results, session_id, false);
            }
        }

        // Truncate to requested limit
        results.truncate(limit);

        // Track in session if session_id provided
        let files: Vec<String> = results.iter().map(|r| r.file_path.clone()).collect();
        self.record_search_in_session(args, "search_code", results.len(), None);
        self.add_files_to_session(args, files);

        // Build file groups if requested
        let file_groups = if include_file_groups {
            Some(group_results_by_file(&results))
        } else {
            None
        };

        // Generate synthesis if requested and chat is configured
        let synthesis: Option<SearchSynthesis> = if include_synthesis {
            if let Some(ref chat_config) = self.config.chat {
                match ResultSynthesizer::new(chat_config) {
                    Ok(synthesizer) => {
                        match synthesizer
                            .synthesize(query, query_analysis.as_ref(), &results)
                            .await
                        {
                            Ok(s) => Some(s),
                            Err(e) => {
                                tracing::warn!("Result synthesis failed: {}", e);
                                None
                            }
                        }
                    }
                    Err(_) => None,
                }
            } else {
                None
            }
        } else {
            None
        };

        // Build response with enriched result fields
        let mut response = json!({
            "results": results.iter().map(|r| {
                let mut result = json!({
                    "file_path": r.file_path,
                    "start_line": r.start_line,
                    "end_line": r.end_line,
                    "language": r.language,
                    "content": r.content,
                    "score": r.score,
                    "content_type": r.content_type,
                    "symbol_scope": r.symbol_scope,
                    "scope_kind": r.scope_kind,
                    "match_reason": r.match_reason
                });
                // Include image_path for PDF pages when requested
                if include_images {
                    if let Some(ref img_path) = r.image_path {
                        result["image_path"] = json!(img_path);
                    }
                }
                result
            }).collect::<Vec<_>>(),
            "search_mode": search_mode
        });

        // Add optional fields
        if let Some(analysis) = &query_analysis {
            response["query_analysis"] = json!({
                "detected_intent": analysis.intent.as_str(),
                "content_types_used": analysis.content_types,
                "expanded_terms": analysis.expanded_terms,
                "reasoning": analysis.reasoning
            });
        }

        if let Some(groups) = file_groups {
            response["file_groups"] = json!(groups
                .iter()
                .map(|g| json!({
                    "file_path": g.file_path,
                    "chunk_count": g.chunk_count,
                    "line_range": [g.line_range.0, g.line_range.1],
                    "symbols_found": g.symbols_found,
                    "chunk_indices": g.chunk_indices,
                    "language": g.language,
                    "content_type": g.content_type
                }))
                .collect::<Vec<_>>());
        }

        if let Some(synth) = synthesis {
            response["synthesis"] = json!({
                "summary": synth.summary,
                "key_findings": synth.key_findings,
                "relationships": synth.relationships,
                "most_relevant": synth.most_relevant,
                "suggested_searches": synth.suggested_searches
            });
        }

        Ok(response)
    }

    async fn handle_get_file(&self, args: &Value) -> Result<Value, McpError> {
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: path", None))?;

        // Resolve path: if relative and root_path is set, resolve against root_path
        let resolved_path = self.resolve_file_path(path)?;

        let start_line = args
            .get("start_line")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32);
        let end_line = args
            .get("end_line")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32);

        let file_content = self
            .search_engine
            .get_file(&resolved_path, start_line, end_line)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        // Track in session if session_id provided
        self.add_files_to_session(args, vec![path.to_string()]);

        Ok(json!({
            "path": resolved_path,
            "content": file_content.content,
            "total_lines": file_content.total_lines,
            "start_line": file_content.start_line,
            "end_line": file_content.end_line
        }))
    }

    async fn handle_list_files(&self, args: &Value) -> Result<Value, McpError> {
        let pattern = args.get("pattern").and_then(|v| v.as_str());

        // Get all indexes to list files from
        let indexes = self.get_search_indexes().await?;

        let mut all_files = Vec::new();
        for index_name in &indexes {
            let files = self
                .search_engine
                .list_files(index_name, pattern)
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            all_files.extend(files);
        }

        // Remove duplicates and sort
        all_files.sort();
        all_files.dedup();

        // If root_path is set, convert relative paths to absolute paths
        let all_files: Vec<String> = if let Some(ref root) = self.root_path {
            all_files
                .into_iter()
                .map(|f| {
                    let p = std::path::Path::new(&f);
                    if p.is_absolute() {
                        f
                    } else {
                        // Strip leading ./ if present
                        let clean = f.strip_prefix("./").unwrap_or(&f);
                        root.join(clean).to_string_lossy().to_string()
                    }
                })
                .collect()
        } else {
            all_files
        };

        Ok(json!({
            "files": all_files,
            "count": all_files.len()
        }))
    }

    async fn handle_ask_codebase(&self, args: &Value) -> Result<Value, McpError> {
        let question = args
            .get("question")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                McpError::invalid_params("Missing required parameter: question", None)
            })?;

        let use_hyde = args.get("hyde").and_then(|v| v.as_bool()).unwrap_or(false)
            || self.config.query.advanced.hyde;
        let use_expand = args
            .get("expand")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
            || self.config.query.advanced.subquestions;
        let use_reasoning_pipeline = args
            .get("use_reasoning_pipeline")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
            || self.config.reasoning.enabled;

        // Use reasoning pipeline if requested or if HyDE/expand are enabled
        if use_reasoning_pipeline || use_hyde || use_expand {
            let reasoning_pipeline = self.reasoning_pipeline.as_ref().ok_or_else(|| {
                McpError::internal_error(
                    "Reasoning pipeline is not available: chat model not configured. Add [chat] section to config.",
                    None,
                )
            })?;

            // Get session context if session_id is provided (Phase 5: Session Memory)
            let session_context = args
                .get("session_id")
                .and_then(|v| v.as_str())
                .and_then(|id| self.session_manager.format_for_prompt(id));

            let limit = self.config.reasoning.max_context_chunks;
            let answer = reasoning_pipeline
                .reason_with_session(
                    question,
                    use_hyde,
                    use_expand,
                    limit,
                    session_context.as_deref(),
                )
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;

            // Track in session
            if args.get("session_id").is_some() {
                let files: Vec<String> =
                    answer.context.iter().map(|r| r.file_path.clone()).collect();
                self.add_files_to_session(args, files);
                self.record_search_in_session(args, "ask_codebase", answer.context.len(), None);
            }

            return Ok(json!({
                "answer": answer.answer,
                "sub_questions": answer.sub_questions,
                "used_hyde": answer.used_hyde,
                "hypothetical_doc": answer.hypothetical_doc,
                "references": answer.context.iter().map(|r| json!({
                    "file_path": r.file_path,
                    "start_line": r.start_line,
                    "end_line": r.end_line,
                    "content": r.content,
                    "language": r.language,
                    "score": r.score
                })).collect::<Vec<_>>()
            }));
        }

        // Use legacy query engine (tool-based search)
        let query_engine = self.query_engine.as_ref().ok_or_else(|| {
            McpError::internal_error(
                "ask_codebase is not available: chat model not configured. Add [chat] section to config.",
                None,
            )
        })?;

        let response = query_engine
            .query(question)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        // Track in session
        if args.get("session_id").is_some() {
            let files: Vec<String> = response
                .references
                .iter()
                .map(|r| r.file_path.clone())
                .collect();
            self.add_files_to_session(args, files);
            self.record_search_in_session(args, "ask_codebase", response.references.len(), None);
        }

        Ok(json!({
            "answer": response.answer,
            "reasoning": response.reasoning,
            "references": response.references.iter().map(|r| json!({
                "file_path": r.file_path,
                "start_line": r.start_line,
                "end_line": r.end_line,
                "content": r.content,
                "language": r.language
            })).collect::<Vec<_>>()
        }))
    }

    async fn handle_debug_issue(&self, args: &Value) -> Result<Value, McpError> {
        let description = args
            .get("description")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                McpError::invalid_params("Missing required parameter: description", None)
            })?;

        let error_text = args.get("error_text").and_then(|v| v.as_str());

        let debug_engine = self.debug_engine.as_ref().ok_or_else(|| {
            McpError::internal_error(
                "debug_issue is not available: chat model not configured. Add [chat] section to config.",
                None,
            )
        })?;

        // Get session context if session_id is provided (Phase 5: Session Memory)
        let session_context = args
            .get("session_id")
            .and_then(|v| v.as_str())
            .and_then(|id| self.session_manager.format_for_prompt(id));

        let analysis = debug_engine
            .analyze_with_session(description, error_text, session_context.as_deref())
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        // Track debug issue in session - this is especially valuable for debugging sessions
        if args.get("session_id").is_some() {
            // Set the problem statement if not already set
            if let Some(session_id) = args.get("session_id").and_then(|v| v.as_str()) {
                let session = self.session_manager.get_or_create(session_id);
                if session.problem_statement.is_none() {
                    self.session_manager.update(
                        session_id,
                        SessionAction::SetProblem(description.to_string()),
                    );
                }
            }

            // Track discovered files from relevant_code
            let files: Vec<String> = analysis
                .relevant_code
                .iter()
                .map(|r| r.file_path.clone())
                .collect();
            self.add_files_to_session(args, files.clone());
            self.record_search_in_session(
                args,
                "debug_issue",
                files.len(),
                Some(analysis.summary.clone()),
            );
        }

        Ok(json!({
            "summary": analysis.summary,
            "likely_causes": analysis.likely_causes.iter().map(|c| json!({
                "description": c.description,
                "confidence": c.confidence,
                "evidence": c.evidence
            })).collect::<Vec<_>>(),
            "relevant_code": analysis.relevant_code.iter().map(|r| json!({
                "file_path": r.file_path,
                "start_line": r.start_line,
                "end_line": r.end_line,
                "content": r.content,
                "language": r.language
            })).collect::<Vec<_>>(),
            "investigation_steps": analysis.investigation_steps.iter().map(|s| json!({
                "step": s.step,
                "action": s.action,
                "rationale": s.rationale
            })).collect::<Vec<_>>(),
            "related_files": analysis.related_files,
            "parsed_error": {
                "error_type": format!("{:?}", analysis.parsed_error.error_type),
                "message": analysis.parsed_error.message,
                "error_code": analysis.parsed_error.error_code,
                "locations": analysis.parsed_error.locations.iter().map(|l| json!({
                    "file_path": l.file_path,
                    "line": l.line,
                    "column": l.column
                })).collect::<Vec<_>>()
            }
        }))
    }

    async fn handle_list_indexes(&self, args: &Value) -> Result<Value, McpError> {
        let type_filter =
            args.get("type")
                .and_then(|v| v.as_str())
                .map(|t| match t.to_lowercase().as_str() {
                    "code" => CollectionType::Code,
                    "logs" => CollectionType::Logs,
                    _ => CollectionType::Code,
                });

        let collections = self
            .search_engine
            .list_collections(type_filter)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "indexes": collections.iter().map(|c| json!({
                "name": c.name,
                "index_name": c.index_name,
                "type": match c.collection_type {
                    CollectionType::Code => "code",
                    CollectionType::Logs => "logs",
                    CollectionType::Docs => "docs",
                }
            })).collect::<Vec<_>>(),
            "count": collections.len()
        }))
    }

    async fn handle_analyze_logs(&self, args: &Value) -> Result<Value, McpError> {
        let log_content = args
            .get("log_content")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                McpError::invalid_params("Missing required parameter: log_content", None)
            })?;

        let log_analysis_engine = self.log_analysis_engine.as_ref().ok_or_else(|| {
            McpError::internal_error(
                "analyze_logs is not available: chat model not configured. Add [chat] section to config.",
                None,
            )
        })?;

        let analysis = log_analysis_engine
            .analyze_content(log_content, "mcp_input")
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "summary": analysis.summary,
            "timeline": analysis.timeline.iter().map(|e| json!({
                "timestamp": e.timestamp.map(|t| t.to_rfc3339()),
                "description": e.description,
                "service": e.service,
                "level": format!("{}", e.level)
            })).collect::<Vec<_>>(),
            "likely_causes": analysis.likely_causes.iter().map(|c| json!({
                "description": c.description,
                "confidence": c.confidence,
                "evidence": c.evidence
            })).collect::<Vec<_>>(),
            "relevant_code": analysis.relevant_code.iter().map(|r| json!({
                "file_path": r.file_path,
                "start_line": r.start_line,
                "end_line": r.end_line,
                "content": r.content,
                "language": r.language
            })).collect::<Vec<_>>(),
            "relevant_logs": analysis.relevant_logs.iter().map(|l| json!({
                "source_file": l.source_file,
                "line_number": l.line_number,
                "timestamp": l.timestamp.map(|t| t.to_rfc3339()),
                "level": format!("{}", l.level),
                "message": l.message
            })).collect::<Vec<_>>(),
            "cross_service_correlations": analysis.cross_service_correlations.iter().map(|c| json!({
                "correlation_type": c.correlation_type,
                "key": c.key,
                "description": c.description,
                "entry_count": c.entries.len()
            })).collect::<Vec<_>>(),
            "investigation_steps": analysis.investigation_steps.iter().map(|s| json!({
                "step": s.step,
                "action": s.action,
                "rationale": s.rationale
            })).collect::<Vec<_>>()
        }))
    }

    async fn handle_search_logs(&self, args: &Value) -> Result<Value, McpError> {
        use crate::logs::LogLevel;

        let log_content = args
            .get("log_content")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                McpError::invalid_params("Missing required parameter: log_content", None)
            })?;

        let min_level = args
            .get("level")
            .and_then(|v| v.as_str())
            .and_then(LogLevel::parse);

        let query = args.get("query").and_then(|v| v.as_str());
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;

        // Parse logs
        let entries = self
            .log_parser
            .parse_content(log_content, "mcp_input", None)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let total_parsed = entries.len();

        // Filter by level
        let filtered: Vec<_> = entries
            .into_iter()
            .filter(|e| {
                if let Some(min) = min_level {
                    e.level >= min
                } else {
                    true
                }
            })
            .filter(|e| {
                if let Some(q) = query {
                    e.message.to_lowercase().contains(&q.to_lowercase())
                } else {
                    true
                }
            })
            .take(limit)
            .collect();

        Ok(json!({
            "entries": filtered.iter().map(|e| json!({
                "timestamp": e.timestamp.map(|t| t.to_rfc3339()),
                "level": format!("{}", e.level),
                "message": e.message,
                "service": e.service,
                "trace_id": e.trace_id,
                "source_file": e.source_file,
                "line_number": e.line_number
            })).collect::<Vec<_>>(),
            "count": filtered.len(),
            "total_parsed": total_parsed
        }))
    }

    async fn handle_web_search(&self, args: &Value) -> Result<Value, McpError> {
        let query = args
            .get("query")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: query", None))?;

        let include_code = args
            .get("include_code_index")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let terse = args.get("terse").and_then(|v| v.as_bool()).unwrap_or(false);

        // Create web search engine
        let web_engine = if include_code {
            crate::web::WebSearchEngine::with_search_engine(
                self.config.clone(),
                self.search_engine.clone(),
            )
            .map_err(|e| McpError::internal_error(e.to_string(), None))?
        } else {
            crate::web::WebSearchEngine::new(self.config.clone())
                .map_err(|e| McpError::internal_error(e.to_string(), None))?
        };

        let index_name = if include_code {
            self.index_name.as_deref()
        } else {
            None
        };

        let answer = web_engine
            .search_with_options(query, include_code, index_name, terse)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        // Track in session if session_id provided
        if let Some(session_id) = args.get("session_id").and_then(|v| v.as_str()) {
            // Record the search query
            self.session_manager.update(
                session_id,
                SessionAction::RecordSearch {
                    query: query.to_string(),
                    tool: "web_search".to_string(),
                    result_count: answer.web_sources.len(),
                    findings_summary: Some(answer.answer.chars().take(200).collect()),
                },
            );

            // Track discovered URLs as relevant files
            let urls: Vec<String> = answer.web_sources.iter().map(|s| s.url.clone()).collect();
            if !urls.is_empty() {
                self.session_manager
                    .update(session_id, SessionAction::AddFiles(urls));
            }
        }

        Ok(json!({
            "answer": answer.answer,
            "web_sources": answer.web_sources.iter().map(|s| json!({
                "url": s.url,
                "title": s.title,
                "excerpt": s.excerpt
            })).collect::<Vec<_>>(),
            "code_references": answer.code_references.iter().map(|c| json!({
                "file_path": c.file_path,
                "start_line": c.start_line,
                "end_line": c.end_line,
                "content": c.content
            })).collect::<Vec<_>>(),
            "queries_used": answer.queries_used,
            "terse": terse
        }))
    }

    async fn handle_web_research(&self, args: &Value) -> Result<Value, McpError> {
        let topic = args
            .get("topic")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: topic", None))?;

        let include_code = args
            .get("include_code_index")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let terse = args.get("terse").and_then(|v| v.as_bool()).unwrap_or(false);

        // Create research engine
        let research_engine = if include_code {
            crate::web::ResearchEngine::with_search_engine(
                self.config.clone(),
                self.search_engine.clone(),
            )
            .map_err(|e| McpError::internal_error(e.to_string(), None))?
        } else {
            crate::web::ResearchEngine::new(self.config.clone())
                .map_err(|e| McpError::internal_error(e.to_string(), None))?
        };

        let index_name = if include_code {
            self.index_name.as_deref()
        } else {
            None
        };

        let manager = research_engine.create_session_manager();
        let report = research_engine
            .research_with_options(topic, include_code, index_name, &manager, false, terse)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        // Track in session if session_id provided
        if let Some(session_id) = args.get("session_id").and_then(|v| v.as_str()) {
            // Record the research query
            self.session_manager.update(
                session_id,
                SessionAction::RecordSearch {
                    query: topic.to_string(),
                    tool: "web_research".to_string(),
                    result_count: report.sources.len(),
                    findings_summary: Some(report.summary.chars().take(300).collect()),
                },
            );

            // Track discovered URLs
            let urls: Vec<String> = report.sources.iter().map(|s| s.url.clone()).collect();
            if !urls.is_empty() {
                self.session_manager
                    .update(session_id, SessionAction::AddFiles(urls));
            }

            // Track all queries used during research
            for query in &report.queries {
                self.session_manager.update(
                    session_id,
                    SessionAction::RecordSearch {
                        query: query.clone(),
                        tool: "web_research_subquery".to_string(),
                        result_count: 0,
                        findings_summary: None,
                    },
                );
            }

            // Add key insight from research summary
            if !report.summary.is_empty() {
                self.session_manager.update(
                    session_id,
                    SessionAction::AddInsight(format!(
                        "Research on '{}': {}",
                        topic,
                        report.summary.chars().take(200).collect::<String>()
                    )),
                );
            }
        }

        Ok(json!({
            "topic": report.topic,
            "summary": report.summary,
            "sections": report.sections.iter().map(|s| json!({
                "heading": s.heading,
                "content": s.content
            })).collect::<Vec<_>>(),
            "sources": report.sources.iter().map(|s| json!({
                "url": s.url,
                "title": s.title,
                "excerpt": s.excerpt
            })).collect::<Vec<_>>(),
            "code_references": report.code_references.iter().map(|c| json!({
                "file_path": c.file_path,
                "start_line": c.start_line,
                "end_line": c.end_line,
                "content": c.content
            })).collect::<Vec<_>>(),
            "queries": report.queries,
            "coverage_score": report.coverage_score,
            "session_id": report.session_id,
            "terse": terse
        }))
    }

    async fn handle_index_docs(&self, args: &Value) -> Result<Value, McpError> {
        use crate::docs::{DocsCrawler, DocsIndexingPipeline};
        use std::path::Path;

        let source = args
            .get("source")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: source", None))?;

        let force = args.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
        let max_pages = args
            .get("max_pages")
            .and_then(|v| v.as_u64())
            .map(|v| v as usize);

        let is_url = DocsCrawler::is_url(source);

        let collection_name = args
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                if is_url {
                    extract_domain_name(source)
                } else {
                    Path::new(source)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("docs")
                        .to_string()
                }
            });

        let mut docs_config = self.config.docs.clone();
        if let Some(max) = max_pages {
            docs_config.max_pages = max;
        }

        let crawler = if is_url {
            DocsCrawler::new(
                docs_config,
                &self.config.web.crawl4ai_url,
                self.config.web.crawl_timeout_secs,
            )
            .map_err(|e| McpError::internal_error(e.to_string(), None))?
        } else {
            DocsCrawler::new_local_only(docs_config)
                .map_err(|e| McpError::internal_error(e.to_string(), None))?
        };

        let pages = if is_url {
            crawler
                .crawl_url(
                    source,
                    &collection_name,
                    self.config.web.max_concurrent_crawls,
                    None,
                )
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?
        } else {
            crawler
                .crawl_local(Path::new(source), &collection_name, None)
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?
        };

        let pipeline = DocsIndexingPipeline::new(self.config.clone());
        let summary = pipeline
            .index(pages, &collection_name, force)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "success": true,
            "collection": collection_name,
            "mode": if is_url { "url" } else { "local" },
            "pages_processed": summary.pages_processed,
            "chunks_created": summary.chunks_created,
            "duration_secs": summary.duration_secs,
            "errors": summary.errors
        }))
    }

    async fn handle_search_docs(&self, args: &Value) -> Result<Value, McpError> {
        use crate::docs::DocsSearchEngine;

        let query = args
            .get("query")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: query", None))?;

        let collection = args.get("collection").and_then(|v| v.as_str());
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;

        let search_engine = DocsSearchEngine::new(self.config.clone())
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let results = if let Some(coll) = collection {
            search_engine
                .search(coll, query, limit)
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?
        } else {
            search_engine
                .search_all(query, limit)
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?
        };

        Ok(json!({
            "results": results.iter().map(|r| json!({
                "source": r.source,
                "title": r.title,
                "content": r.content,
                "header_hierarchy": r.header_hierarchy,
                "current_section": r.current_section,
                "library_name": r.library_name,
                "score": r.score,
                "collection": r.collection
            })).collect::<Vec<_>>(),
            "count": results.len()
        }))
    }

    async fn handle_list_docs(&self, _args: &Value) -> Result<Value, McpError> {
        use crate::docs::DocsSearchEngine;

        let search_engine = DocsSearchEngine::new(self.config.clone())
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let collections = search_engine
            .list_collections()
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "collections": collections.iter().map(|c| json!({
                "name": c.name,
                "display_name": c.display_name,
                "chunk_count": c.chunk_count
            })).collect::<Vec<_>>(),
            "count": collections.len()
        }))
    }

    async fn handle_generate_docs(&self, args: &Value) -> Result<Value, McpError> {
        let chat_config = self.config.chat.clone().ok_or_else(|| {
            McpError::internal_error(
                "generate_docs is not available: chat model not configured. Add [chat] section to config.",
                None,
            )
        })?;

        let output = args
            .get("output")
            .and_then(|v| v.as_str())
            .unwrap_or("./docs");

        let index = self.get_single_index_or_discover(args).await?;

        let sections: Option<Vec<String>> =
            args.get("sections").and_then(|v| v.as_array()).map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            });

        let force = args.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
        let dry_run = args
            .get("dry_run")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let mut engine = DocgenEngine::new(
            chat_config,
            self.search_engine.clone(),
            index.clone(),
            false,
            force,
            dry_run,
        )
        .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let result = engine
            .generate(output, sections)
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

    async fn handle_find_symbol(&self, args: &Value) -> Result<Value, McpError> {
        let name = args
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: name", None))?;

        let kind_str = args.get("kind").and_then(|v| v.as_str());
        let file = args.get("file").and_then(|v| v.as_str());
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;

        let index_name = self.get_single_index_or_discover(args).await?;

        let symbol_index = SymbolIndex::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let mut query = SymbolQuery::new().name(name);

        if let Some(kind) = kind_str {
            if let Some(symbol_kind) = SymbolKind::parse(kind) {
                query = query.kind(symbol_kind);
            }
        }

        if let Some(file_path) = file {
            query = query.file(file_path);
        }

        query = query.limit(limit);

        let results = symbol_index
            .search(&query)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        // Track in session if session_id provided
        let symbols: Vec<String> = results.iter().map(|r| r.symbol.name.clone()).collect();
        let files: Vec<String> = results.iter().map(|r| r.symbol.file_path.clone()).collect();
        self.record_search_in_session(args, "find_symbol", results.len(), None);
        self.add_symbols_to_session(args, symbols);
        self.add_files_to_session(args, files);

        Ok(json!({
            "symbols": results.iter().map(|r| json!({
                "name": r.symbol.name,
                "qualified_name": r.symbol.qualified_name,
                "kind": r.symbol.kind.as_str(),
                "file_path": r.symbol.file_path,
                "start_line": r.symbol.start_line,
                "end_line": r.symbol.end_line,
                "signature": r.symbol.signature,
                "containing_type": r.symbol.containing_type,
                "visibility": r.symbol.visibility.as_str(),
                "score": r.score
            })).collect::<Vec<_>>(),
            "count": results.len()
        }))
    }

    async fn handle_call_graph(&self, args: &Value) -> Result<Value, McpError> {
        use crate::symbols::{CallDirection, CallGraphNode, SymbolStore};

        let symbol = args
            .get("symbol")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: symbol", None))?;

        let direction_str = args
            .get("direction")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                McpError::invalid_params("Missing required parameter: direction", None)
            })?;

        let direction = CallDirection::parse(direction_str).ok_or_else(|| {
            McpError::invalid_params(
                format!(
                    "Invalid direction '{}'. Must be 'callers', 'callees', or 'both'",
                    direction_str
                ),
                None,
            )
        })?;

        let depth = args.get("depth").and_then(|v| v.as_u64()).unwrap_or(1) as u32;

        let index_name = self.get_single_index_or_discover(args).await?;
        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        // Helper to collect symbol names from a call graph tree
        fn collect_symbols(node: &CallGraphNode, symbols: &mut Vec<String>) {
            symbols.push(node.name.clone());
            for child in &node.children {
                collect_symbols(child, symbols);
            }
        }

        let result = match direction {
            CallDirection::Callers => {
                let result = store
                    .get_callers(symbol, depth)
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;

                // Track discovered symbols in session
                if args.get("session_id").is_some() {
                    let mut symbols = Vec::new();
                    collect_symbols(&result, &mut symbols);
                    self.add_symbols_to_session(args, symbols.clone());
                    self.record_search_in_session(
                        args,
                        "call_graph",
                        symbols.len(),
                        Some(format!("callers of {}", symbol)),
                    );
                }

                json!({
                    "symbol": symbol,
                    "direction": "callers",
                    "depth": depth,
                    "call_graph": result
                })
            }
            CallDirection::Callees => {
                let result = store
                    .get_callees(symbol, depth)
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;

                if args.get("session_id").is_some() {
                    let mut symbols = Vec::new();
                    collect_symbols(&result, &mut symbols);
                    self.add_symbols_to_session(args, symbols.clone());
                    self.record_search_in_session(
                        args,
                        "call_graph",
                        symbols.len(),
                        Some(format!("callees of {}", symbol)),
                    );
                }

                json!({
                    "symbol": symbol,
                    "direction": "callees",
                    "depth": depth,
                    "call_graph": result
                })
            }
            CallDirection::Both => {
                let callers = store
                    .get_callers(symbol, depth)
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
                let callees = store
                    .get_callees(symbol, depth)
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;

                if args.get("session_id").is_some() {
                    let mut symbols = Vec::new();
                    collect_symbols(&callers, &mut symbols);
                    collect_symbols(&callees, &mut symbols);
                    self.add_symbols_to_session(args, symbols.clone());
                    self.record_search_in_session(
                        args,
                        "call_graph",
                        symbols.len(),
                        Some(format!("callers and callees of {}", symbol)),
                    );
                }

                json!({
                    "symbol": symbol,
                    "direction": "both",
                    "depth": depth,
                    "callers": callers,
                    "callees": callees
                })
            }
        };

        Ok(result)
    }

    async fn handle_find_references(&self, args: &Value) -> Result<Value, McpError> {
        use crate::symbols::SymbolStore;

        let symbol = args
            .get("symbol")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: symbol", None))?;

        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;

        let index_name = self.get_single_index_or_discover(args).await?;
        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let references = store
            .find_references_to(symbol, limit)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        // Track discovered files and symbols in session
        if args.get("session_id").is_some() {
            let files: Vec<String> = references.iter().map(|r| r.file_path.clone()).collect();
            let symbols: Vec<String> = references.iter().map(|r| r.name.clone()).collect();
            self.add_files_to_session(args, files);
            self.add_symbols_to_session(args, symbols);
            self.record_search_in_session(args, "find_references", references.len(), None);
        }

        Ok(json!({
            "symbol": symbol,
            "references": references.iter().map(|r| json!({
                "name": r.name,
                "qualified_name": r.qualified_name,
                "kind": r.kind.as_str(),
                "file_path": r.file_path,
                "start_line": r.start_line,
                "end_line": r.end_line,
                "signature": r.signature
            })).collect::<Vec<_>>(),
            "count": references.len()
        }))
    }

    async fn handle_find_definition(&self, args: &Value) -> Result<Value, McpError> {
        use crate::symbols::SymbolStore;

        let symbol = args
            .get("symbol")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: symbol", None))?;

        let index_name = self.get_single_index_or_discover(args).await?;
        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let definition = store
            .find_definition(symbol)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        match definition {
            Some(def) => {
                // Track discovered file and symbol in session
                if args.get("session_id").is_some() {
                    self.add_files_to_session(args, vec![def.file_path.clone()]);
                    self.add_symbols_to_session(args, vec![def.name.clone()]);
                    self.record_search_in_session(
                        args,
                        "find_definition",
                        1,
                        Some(format!("Found definition of {}", symbol)),
                    );
                }

                Ok(json!({
                    "found": true,
                    "symbol": symbol,
                    "definition": {
                        "name": def.name,
                        "qualified_name": def.qualified_name,
                        "kind": def.kind.as_str(),
                        "file_path": def.file_path,
                        "start_line": def.start_line,
                        "end_line": def.end_line,
                        "signature": def.signature,
                        "containing_type": def.containing_type,
                        "visibility": def.visibility.as_str()
                    }
                }))
            }
            None => {
                if args.get("session_id").is_some() {
                    self.record_search_in_session(
                        args,
                        "find_definition",
                        0,
                        Some(format!("Definition not found for {}", symbol)),
                    );
                }

                Ok(json!({
                    "found": false,
                    "symbol": symbol,
                    "definition": null
                }))
            }
        }
    }

    async fn handle_find_implementations(&self, args: &Value) -> Result<Value, McpError> {
        use crate::symbols::SymbolStore;

        let trait_name = args
            .get("trait_name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                McpError::invalid_params("Missing required parameter: trait_name", None)
            })?;

        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;

        let index_name = self.get_single_index_or_discover(args).await?;
        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let implementations = store
            .find_implementations(trait_name, limit)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        // Track discovered files and implementations in session
        if args.get("session_id").is_some() {
            let files: Vec<String> = implementations
                .iter()
                .map(|s| s.file_path.clone())
                .collect();
            let symbols: Vec<String> = implementations.iter().map(|s| s.name.clone()).collect();
            self.add_files_to_session(args, files);
            self.add_symbols_to_session(args, symbols);
            self.record_search_in_session(
                args,
                "find_implementations",
                implementations.len(),
                None,
            );
        }

        Ok(json!({
            "trait_name": trait_name,
            "implementations": implementations.iter().map(|s| json!({
                "name": s.name,
                "qualified_name": s.qualified_name,
                "kind": s.kind.as_str(),
                "file_path": s.file_path,
                "start_line": s.start_line,
                "end_line": s.end_line,
                "signature": s.signature
            })).collect::<Vec<_>>(),
            "count": implementations.len()
        }))
    }

    async fn handle_impact_analysis(&self, args: &Value) -> Result<Value, McpError> {
        use crate::symbols::SymbolStore;

        let symbol = args
            .get("symbol")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: symbol", None))?;

        let depth = args.get("depth").and_then(|v| v.as_u64()).unwrap_or(3) as u32;

        let index_name = self.get_single_index_or_discover(args).await?;
        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let impact = store
            .impact_analysis(symbol, depth)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        // Track impact analysis results in session
        if args.get("session_id").is_some() {
            let files: Vec<String> = impact.affected_files.clone();
            let symbols: Vec<String> = impact
                .direct_callers
                .iter()
                .chain(impact.transitive_callers.iter())
                .map(|s| s.name.clone())
                .collect();
            self.add_files_to_session(args, files);
            self.add_symbols_to_session(args, symbols.clone());
            self.record_search_in_session(
                args,
                "impact_analysis",
                symbols.len(),
                Some(format!("impact_analysis({})", symbol)),
            );
        }

        Ok(json!(impact))
    }

    async fn handle_diff_analyze(&self, args: &Value) -> Result<Value, McpError> {
        use crate::git::{analyze_diff_impact, GitRepo};

        let range = args
            .get("range")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: range", None))?;

        let include_impact = args
            .get("include_impact")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);

        let current_dir =
            std::env::current_dir().map_err(|e| McpError::internal_error(e.to_string(), None))?;

        if !GitRepo::is_git_repo(&current_dir) {
            return Err(McpError::internal_error(
                "Not a git repository. Run this command from within a git repository.",
                None,
            ));
        }

        let repo = GitRepo::open(&current_dir)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let (base_ref, head_ref) = GitRepo::parse_range(range)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let diff = repo
            .diff_analyze(&base_ref, &head_ref)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        if include_impact {
            let index_name = self.get_single_index_or_discover(args).await?;
            let impact = analyze_diff_impact(&self.config, &index_name, &diff)
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;

            Ok(json!({
                "diff": {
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
                    "summary": diff.summary
                },
                "impact": impact
            }))
        } else {
            Ok(json!({
                "diff": {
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
                    "summary": diff.summary
                }
            }))
        }
    }

    async fn handle_blame_search(&self, args: &Value) -> Result<Value, McpError> {
        use crate::git::GitRepo;

        let query = args
            .get("query")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: query", None))?;

        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;

        let current_dir =
            std::env::current_dir().map_err(|e| McpError::internal_error(e.to_string(), None))?;

        if !GitRepo::is_git_repo(&current_dir) {
            return Err(McpError::internal_error(
                "Not a git repository. Run this command from within a git repository.",
                None,
            ));
        }

        let repo = GitRepo::open(&current_dir)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        // Get files to search
        let search_files: Vec<String> = args
            .get("files")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_else(|| {
                // Default to recently changed files
                repo.changed_files("HEAD~50", "HEAD").unwrap_or_default()
            });

        let results = repo
            .blame_search_files(&search_files, query)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let results: Vec<_> = results.into_iter().take(limit).collect();

        Ok(json!({
            "query": query,
            "results": results.iter().map(|(file, entry)| json!({
                "file": file,
                "commit": entry.commit_sha,
                "short_sha": entry.short_sha,
                "author": entry.author,
                "email": entry.email,
                "message": entry.message,
                "lines": format!("{}-{}", entry.start_line, entry.end_line),
                "timestamp": entry.timestamp
            })).collect::<Vec<_>>(),
            "count": results.len()
        }))
    }

    async fn handle_change_impact(&self, args: &Value) -> Result<Value, McpError> {
        use crate::git::{analyze_file_impact, GitRepo};

        let file = args
            .get("file")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: file", None))?;

        // Normalize file path to match index format (./path/to/file)
        let normalized_path = if file.starts_with("./") {
            file.to_string()
        } else if file.starts_with('/') {
            let current_dir = std::env::current_dir()
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;
            match std::path::Path::new(file).strip_prefix(&current_dir) {
                Ok(rel) => format!("./{}", rel.display()),
                Err(_) => file.to_string(),
            }
        } else {
            format!("./{}", file)
        };

        let current_dir =
            std::env::current_dir().map_err(|e| McpError::internal_error(e.to_string(), None))?;

        if !GitRepo::is_git_repo(&current_dir) {
            return Err(McpError::internal_error(
                "Not a git repository. Run this command from within a git repository.",
                None,
            ));
        }

        let index_name = self.get_single_index_or_discover(args).await?;
        let impact = analyze_file_impact(&self.config, &index_name, &normalized_path)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!(impact))
    }

    async fn handle_type_hierarchy(&self, args: &Value) -> Result<Value, McpError> {
        use crate::symbols::{SymbolStore, TypeHierarchyDirection};

        let type_name = args
            .get("type_name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                McpError::invalid_params("Missing required parameter: type_name", None)
            })?;

        let direction = args
            .get("direction")
            .and_then(|v| v.as_str())
            .and_then(TypeHierarchyDirection::parse)
            .unwrap_or(TypeHierarchyDirection::Both);

        let depth = args
            .get("depth")
            .and_then(|v| v.as_u64())
            .map(|d| d as u32)
            .unwrap_or(3);

        let index_name = self.get_single_index_or_discover(args).await?;
        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let hierarchy = store
            .get_type_hierarchy(type_name, direction, depth)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!(hierarchy))
    }

    async fn handle_find_type_implementations(&self, args: &Value) -> Result<Value, McpError> {
        use crate::symbols::SymbolStore;

        let pattern = args
            .get("pattern")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: pattern", None))?;

        let limit = args
            .get("limit")
            .and_then(|v| v.as_u64())
            .map(|l| l as usize)
            .unwrap_or(50);

        let index_name = self.get_single_index_or_discover(args).await?;
        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let implementations = store
            .find_type_implementations(pattern, limit)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!(implementations))
    }

    async fn handle_find_generic_instantiations(&self, args: &Value) -> Result<Value, McpError> {
        use crate::symbols::SymbolStore;

        let generic_type = args
            .get("generic_type")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                McpError::invalid_params("Missing required parameter: generic_type", None)
            })?;

        let limit = args
            .get("limit")
            .and_then(|v| v.as_u64())
            .map(|l| l as usize)
            .unwrap_or(50);

        let index_name = self.get_single_index_or_discover(args).await?;
        let store = SymbolStore::new(self.config.clone(), &index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let instantiations = store
            .find_generic_instantiations(generic_type, limit)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!(instantiations))
    }

    // Session management handlers (Phase 5)

    async fn handle_get_session_summary(&self, args: &Value) -> Result<Value, McpError> {
        let session_id = args
            .get("session_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                McpError::invalid_params("Missing required parameter: session_id", None)
            })?;

        let context = self.session_manager.get_context_for_llm(session_id);

        match context {
            Some(ctx) => Ok(json!({
                "session_id": ctx.session_id,
                "problem_statement": ctx.problem_statement,
                "current_hypothesis": ctx.current_hypothesis,
                "context_summary": ctx.context_summary,
                "search_count": ctx.search_count,
                "symbols_discovered": ctx.symbols_discovered,
                "files_explored": ctx.files_explored,
                "key_insights": ctx.key_insights,
                "recent_searches": ctx.recent_searches.iter().map(|s| json!({
                    "query": s.query,
                    "tool": s.tool,
                    "result_count": s.result_count,
                    "was_useful": s.was_useful,
                    "findings_summary": s.findings_summary
                })).collect::<Vec<_>>(),
                "recent_failures": ctx.recent_failures.iter().map(|f| json!({
                    "description": f.description,
                    "reason": f.reason,
                    "alternatives": f.alternatives
                })).collect::<Vec<_>>(),
                "recent_approaches": ctx.recent_approaches.iter().map(|a| json!({
                    "description": a.description,
                    "success": a.success,
                    "outcome": a.outcome,
                    "related_files": a.related_files,
                    "related_symbols": a.related_symbols
                })).collect::<Vec<_>>(),
                "formatted_context": self.session_manager.format_for_prompt(session_id)
            })),
            None => Ok(json!({
                "session_id": session_id,
                "message": "Session not found or empty. A new session will be created on first tool use with this session_id.",
                "search_count": 0,
                "symbols_discovered": [],
                "files_explored": [],
                "key_insights": [],
                "recent_searches": [],
                "recent_failures": [],
                "recent_approaches": []
            })),
        }
    }

    async fn handle_clear_session(&self, args: &Value) -> Result<Value, McpError> {
        let session_id = args
            .get("session_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                McpError::invalid_params("Missing required parameter: session_id", None)
            })?;

        let cleared = self.session_manager.clear(session_id);

        Ok(json!({
            "session_id": session_id,
            "cleared": cleared,
            "message": if cleared { "Session cleared successfully" } else { "Session not found" }
        }))
    }

    async fn handle_record_attempt(&self, args: &Value) -> Result<Value, McpError> {
        let session_id = args
            .get("session_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                McpError::invalid_params("Missing required parameter: session_id", None)
            })?;

        let description = args
            .get("description")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                McpError::invalid_params("Missing required parameter: description", None)
            })?;

        let success = args.get("success").and_then(|v| v.as_bool());
        let outcome = args
            .get("outcome")
            .and_then(|v| v.as_str())
            .map(String::from);
        let failure_reason = args.get("failure_reason").and_then(|v| v.as_str());

        let related_files: Vec<String> = args
            .get("related_files")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        let related_symbols: Vec<String> = args
            .get("related_symbols")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        let alternatives: Vec<String> = args
            .get("alternatives")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        // Record as approach
        self.session_manager.update(
            session_id,
            SessionAction::RecordApproach {
                description: description.to_string(),
                success,
                outcome: outcome.clone(),
                related_files: related_files.clone(),
                related_symbols: related_symbols.clone(),
            },
        );

        // If it failed, also record as a failed attempt to avoid
        if success == Some(false) {
            if let Some(reason) = failure_reason {
                self.session_manager.update(
                    session_id,
                    SessionAction::RecordFailure {
                        description: description.to_string(),
                        reason: reason.to_string(),
                        alternatives: alternatives.clone(),
                    },
                );
            }
        }

        Ok(json!({
            "session_id": session_id,
            "recorded": true,
            "description": description,
            "success": success,
            "outcome": outcome
        }))
    }

    async fn handle_add_session_insight(&self, args: &Value) -> Result<Value, McpError> {
        let session_id = args
            .get("session_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                McpError::invalid_params("Missing required parameter: session_id", None)
            })?;

        let insight = args
            .get("insight")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: insight", None))?;

        self.session_manager
            .update(session_id, SessionAction::AddInsight(insight.to_string()));

        Ok(json!({
            "session_id": session_id,
            "insight_added": insight
        }))
    }

    async fn handle_set_session_problem(&self, args: &Value) -> Result<Value, McpError> {
        let session_id = args
            .get("session_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                McpError::invalid_params("Missing required parameter: session_id", None)
            })?;

        let problem = args
            .get("problem")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: problem", None))?;

        let hypothesis = args.get("hypothesis").and_then(|v| v.as_str());

        self.session_manager
            .update(session_id, SessionAction::SetProblem(problem.to_string()));

        if let Some(hyp) = hypothesis {
            self.session_manager
                .update(session_id, SessionAction::SetHypothesis(hyp.to_string()));
        }

        Ok(json!({
            "session_id": session_id,
            "problem_set": problem,
            "hypothesis_set": hypothesis
        }))
    }

    async fn handle_list_sessions(&self, _args: &Value) -> Result<Value, McpError> {
        let sessions = self.session_manager.list_sessions();

        Ok(json!({
            "sessions": sessions.iter().map(|s| json!({
                "id": s.id,
                "created_at": s.created_at.to_rfc3339(),
                "last_accessed": s.last_accessed.to_rfc3339(),
                "search_count": s.search_count,
                "symbols_count": s.symbols_count,
                "files_count": s.files_count,
                "problem_statement": s.problem_statement
            })).collect::<Vec<_>>(),
            "total_sessions": sessions.len()
        }))
    }

    async fn handle_query_structure(&self, args: &Value) -> Result<Value, McpError> {
        let language = args
            .get("language")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                McpError::invalid_params("Missing required parameter: language", None)
            })?;

        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
        let find_type = args.get("find_type").and_then(|v| v.as_str());
        let name_pattern = args.get("name_pattern").and_then(|v| v.as_str());
        let custom_pattern = args.get("pattern").and_then(|v| v.as_str());

        // Determine root path
        let root_path = self.root_path.clone().ok_or_else(|| {
            McpError::invalid_params(
                "query_structure requires --root path to be set when starting the server",
                None,
            )
        })?;

        let probe = ProbeSearch::new(&root_path);

        if !probe.is_available() {
            return Err(McpError::internal_error(
                "Probe binary not available. Install with 'cargo install probe-code' or 'brew install probe-code'",
                None,
            ));
        }

        // Use convenience shortcuts or custom pattern
        let results = if let Some(ft) = find_type {
            let pattern = name_pattern.unwrap_or(".*");
            match ft {
                "functions" => probe
                    .find_functions(pattern, language, limit)
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?,
                "types" => probe
                    .find_types(pattern, language, limit)
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?,
                "calls" => probe
                    .find_calls(pattern, language, limit)
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?,
                _ => {
                    return Err(McpError::invalid_params(
                        format!(
                            "Unknown find_type: {}. Use 'functions', 'types', or 'calls'",
                            ft
                        ),
                        None,
                    ));
                }
            }
        } else if let Some(pattern) = custom_pattern {
            probe
                .ast_query(pattern, language, limit)
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?
        } else {
            return Err(McpError::invalid_params(
                "Either 'pattern' or 'find_type' must be provided",
                None,
            ));
        };

        Ok(json!({
            "matches": results.iter().enumerate().map(|(i, r)| json!({
                "file": r.file,
                "lines": r.lines,
                "pattern": r.pattern,
                "code": r.code,
                "captures": r.captures.iter().map(|c| json!({
                    "name": c.name,
                    "text": c.text
                })).collect::<Vec<_>>(),
                "rank": i + 1
            })).collect::<Vec<_>>(),
            "count": results.len(),
            "language": language,
            "probe_version": probe.version()
        }))
    }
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
                title: Some("Codebase Context".to_string()),
                version: env!("CARGO_PKG_VERSION").to_string(),
                icons: None,
                website_url: None,
            },
            instructions: Some(
                "This server provides tools to search an indexed codebase. \
                 Use search_code for semantic search, get_file to read files, \
                 and list_files to see what's indexed."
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
            tools: Self::create_tools(
                self.query_engine.is_some(),
                self.debug_engine.is_some(),
                self.log_analysis_engine.is_some(),
            ),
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
            "search_code" => self.handle_search_code(&args_value).await,
            "get_file" => self.handle_get_file(&args_value).await,
            "list_files" => self.handle_list_files(&args_value).await,
            "list_indexes" => self.handle_list_indexes(&args_value).await,
            "ask_codebase" => self.handle_ask_codebase(&args_value).await,
            "debug_issue" => self.handle_debug_issue(&args_value).await,
            "analyze_logs" => self.handle_analyze_logs(&args_value).await,
            "search_logs" => self.handle_search_logs(&args_value).await,
            "web_search" => self.handle_web_search(&args_value).await,
            "web_research" => self.handle_web_research(&args_value).await,
            "index_docs" => self.handle_index_docs(&args_value).await,
            "search_docs" => self.handle_search_docs(&args_value).await,
            "list_docs" => self.handle_list_docs(&args_value).await,
            "generate_docs" => self.handle_generate_docs(&args_value).await,
            "find_symbol" => self.handle_find_symbol(&args_value).await,
            "call_graph" => self.handle_call_graph(&args_value).await,
            "find_references" => self.handle_find_references(&args_value).await,
            "find_definition" => self.handle_find_definition(&args_value).await,
            "find_implementations" => self.handle_find_implementations(&args_value).await,
            "impact_analysis" => self.handle_impact_analysis(&args_value).await,
            "diff_analyze" => self.handle_diff_analyze(&args_value).await,
            "blame_search" => self.handle_blame_search(&args_value).await,
            "change_impact" => self.handle_change_impact(&args_value).await,
            "type_hierarchy" => self.handle_type_hierarchy(&args_value).await,
            "find_type_implementations" => self.handle_find_type_implementations(&args_value).await,
            "find_generic_instantiations" => {
                self.handle_find_generic_instantiations(&args_value).await
            }
            // Session management tools (Phase 5)
            "get_session_summary" => self.handle_get_session_summary(&args_value).await,
            "clear_session" => self.handle_clear_session(&args_value).await,
            "record_attempt" => self.handle_record_attempt(&args_value).await,
            "add_session_insight" => self.handle_add_session_insight(&args_value).await,
            "set_session_problem" => self.handle_set_session_problem(&args_value).await,
            "list_sessions" => self.handle_list_sessions(&args_value).await,
            // AST pattern matching tool (probe integration)
            "query_structure" => self.handle_query_structure(&args_value).await,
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

/// Helper to create a JSON schema object from a serde_json Value
fn create_schema(schema: Value) -> Map<String, Value> {
    schema.as_object().cloned().unwrap_or_default()
}

/// Extract domain name from URL for use as collection name
fn extract_domain_name(url: &str) -> String {
    url.trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or("docs")
        .replace('.', "-")
        .to_string()
}
