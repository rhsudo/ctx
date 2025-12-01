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
use std::sync::Arc;

use crate::config::Config;
use crate::debug::DebugEngine;
use crate::docgen::DocgenEngine;
use crate::logs::{LogAnalysisEngine, LogParser};
use crate::search::{CollectionType, QueryContext, ReasoningPipeline, SearchEngine};
use crate::symbols::{SymbolIndex, SymbolKind, SymbolQuery};

use super::query::QueryEngine;

/// MCP Server for the indexer
pub struct McpServer {
    config: Config,
    index_name: String,
}

impl McpServer {
    pub fn new(config: Config, index_name: String) -> Self {
        Self { config, index_name }
    }

    /// Start the MCP server with stdio transport
    pub async fn serve_stdio(&self) -> Result<()> {
        tracing::info!("Starting MCP server with stdio transport");

        let handler = McpHandler::new(self.config.clone(), self.index_name.clone()).await?;
        let transport = stdio();

        let server = serve_server(handler, transport).await?;
        server.waiting().await?;

        Ok(())
    }

    /// Start the MCP server with SSE transport
    pub async fn serve_sse(&self, host: &str, port: u16) -> Result<()> {
        tracing::info!("Starting MCP server with SSE transport on {}:{}", host, port);

        let config = self.config.clone();
        let index_name = self.index_name.clone();

        let addr: SocketAddr = format!("{}:{}", host, port).parse()?;
        let sse_server = SseServer::serve(addr).await?;

        let ct = sse_server.with_service(move || {
            // Note: This creates a new handler for each connection
            let config = config.clone();
            let index_name = index_name.clone();
            futures::executor::block_on(async { McpHandler::new(config, index_name).await.unwrap() })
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
    query_engine: Option<Arc<QueryEngine>>,
    reasoning_pipeline: Option<Arc<ReasoningPipeline>>,
    debug_engine: Option<Arc<DebugEngine>>,
    log_analysis_engine: Option<Arc<LogAnalysisEngine>>,
    log_parser: Arc<LogParser>,
    index_name: String,
    config: Config,
}

impl McpHandler {
    async fn new(config: Config, index_name: String) -> Result<Self> {
        let search_engine = Arc::new(SearchEngine::new(config.clone()).await?);
        let log_parser = Arc::new(LogParser::default());

        // Create QueryEngine, ReasoningPipeline, DebugEngine, and LogAnalysisEngine if chat is configured
        let (query_engine, reasoning_pipeline, debug_engine, log_analysis_engine) = if config.is_chat_configured() {
            let chat_config = config.chat.clone().unwrap();
            let query = Some(Arc::new(QueryEngine::new(
                chat_config.clone(),
                search_engine.clone(),
                index_name.clone(),
            )?));
            let reasoning = Some(Arc::new(ReasoningPipeline::new(
                chat_config.clone(),
                config.reasoning.clone(),
                search_engine.clone(),
                index_name.clone(),
            )?));
            let debug = Some(Arc::new(DebugEngine::new(
                chat_config.clone(),
                search_engine.clone(),
                index_name.clone(),
            )?));
            let log_analysis = Some(Arc::new(LogAnalysisEngine::new(
                chat_config,
                search_engine.clone(),
                vec![index_name.clone()],
            )?));
            (query, reasoning, debug, log_analysis)
        } else {
            (None, None, None, None)
        };

        Ok(Self {
            search_engine,
            query_engine,
            reasoning_pipeline,
            debug_engine,
            log_analysis_engine,
            log_parser,
            index_name,
            config,
        })
    }

    fn create_tools(has_query_engine: bool, has_debug_engine: bool, has_log_analysis: bool) -> Vec<Tool> {
        let mut tools = vec![
            Tool {
                name: Cow::Borrowed("search_code"),
                title: Some("Search Code".to_string()),
                description: Some(Cow::Borrowed(
                    "Search the indexed codebase using semantic similarity. Returns relevant code chunks with file paths and line numbers.",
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
                    "Get file content by path. Supports optional line range for reading specific portions of large files."
                )),
                input_schema: Arc::new(create_schema(json!({
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "The file path to read"
                        },
                        "start_line": {
                            "type": "integer",
                            "description": "Optional 1-based start line (inclusive). Omit to start from beginning."
                        },
                        "end_line": {
                            "type": "integer",
                            "description": "Optional 1-based end line (inclusive). Omit to read to end of file."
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
                    "Search the web using SearXNG and synthesize an answer from the results. Can optionally include local code index results.",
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
                "Search for code symbols (functions, methods, classes, structs, traits, etc.) by name. Returns symbol definitions with file paths, line numbers, and signatures.",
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
                "Analyze call relationships for a function or method. Find what calls it (callers) or what it calls (callees), with configurable depth for call chain traversal.",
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
                    }
                },
                "required": ["generic_type"]
            }))),
            output_schema: None,
            annotations: None,
            icons: None,
            meta: None,
        });

        tools
    }

    async fn handle_search_code(&self, args: &Value) -> Result<Value, McpError> {
        let query = args.get("query").and_then(|v| v.as_str()).ok_or_else(|| {
            McpError::invalid_params("Missing required parameter: query", None)
        })?;

        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;

        // Use code search context for automatic query transformation
        let context = QueryContext::for_code_search();
        let results = self
            .search_engine
            .search_with_context(&self.index_name, query, limit, &context)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "results": results.iter().map(|r| json!({
                "file_path": r.file_path,
                "start_line": r.start_line,
                "end_line": r.end_line,
                "language": r.language,
                "content": r.content,
                "score": r.score
            })).collect::<Vec<_>>()
        }))
    }

    async fn handle_get_file(&self, args: &Value) -> Result<Value, McpError> {
        let path = args.get("path").and_then(|v| v.as_str()).ok_or_else(|| {
            McpError::invalid_params("Missing required parameter: path", None)
        })?;

        let start_line = args.get("start_line").and_then(|v| v.as_u64()).map(|v| v as u32);
        let end_line = args.get("end_line").and_then(|v| v.as_u64()).map(|v| v as u32);

        let file_content = self
            .search_engine
            .get_file(path, start_line, end_line)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "path": path,
            "content": file_content.content,
            "total_lines": file_content.total_lines,
            "start_line": file_content.start_line,
            "end_line": file_content.end_line
        }))
    }

    async fn handle_list_files(&self, args: &Value) -> Result<Value, McpError> {
        let pattern = args.get("pattern").and_then(|v| v.as_str());

        let files = self
            .search_engine
            .list_files(&self.index_name, pattern)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!({
            "files": files,
            "count": files.len()
        }))
    }

    async fn handle_ask_codebase(&self, args: &Value) -> Result<Value, McpError> {
        let question = args
            .get("question")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: question", None))?;

        let use_hyde = args.get("hyde").and_then(|v| v.as_bool()).unwrap_or(false)
            || self.config.query.advanced.hyde;
        let use_expand = args.get("expand").and_then(|v| v.as_bool()).unwrap_or(false)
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

            let limit = self.config.reasoning.max_context_chunks;
            let answer = reasoning_pipeline
                .reason(question, use_hyde, use_expand, limit)
                .await
                .map_err(|e| McpError::internal_error(e.to_string(), None))?;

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

        let analysis = debug_engine
            .analyze(description, error_text)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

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
        let type_filter = args.get("type").and_then(|v| v.as_str()).map(|t| {
            match t.to_lowercase().as_str() {
                "code" => CollectionType::Code,
                "logs" => CollectionType::Logs,
                _ => CollectionType::Code,
            }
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
            Some(self.index_name.as_str())
        } else {
            None
        };

        let answer = web_engine
            .search(query, include_code, index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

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
            "queries_used": answer.queries_used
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
            Some(self.index_name.as_str())
        } else {
            None
        };

        let manager = research_engine.create_session_manager();
        let report = research_engine
            .research(topic, include_code, index_name, &manager)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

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
            "session_id": report.session_id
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
        let max_pages = args.get("max_pages").and_then(|v| v.as_u64()).map(|v| v as usize);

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

        let index = args
            .get("index")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.index_name.clone());

        let sections: Option<Vec<String>> = args
            .get("sections")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(String::from)).collect());

        let force = args.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
        let dry_run = args.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(false);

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

        let symbol_index = SymbolIndex::new(self.config.clone(), &self.index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let mut query = SymbolQuery::new().name(name);

        if let Some(kind) = kind_str {
            if let Some(symbol_kind) = SymbolKind::from_str(kind) {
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
        use crate::symbols::{CallDirection, SymbolStore};

        let symbol = args
            .get("symbol")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: symbol", None))?;

        let direction_str = args
            .get("direction")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: direction", None))?;

        let direction = CallDirection::from_str(direction_str)
            .ok_or_else(|| McpError::invalid_params(
                format!("Invalid direction '{}'. Must be 'callers', 'callees', or 'both'", direction_str),
                None
            ))?;

        let depth = args.get("depth").and_then(|v| v.as_u64()).unwrap_or(1) as u32;

        let store = SymbolStore::new(self.config.clone(), &self.index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        match direction {
            CallDirection::Callers => {
                let result = store
                    .get_callers(symbol, depth)
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
                Ok(json!({
                    "symbol": symbol,
                    "direction": "callers",
                    "depth": depth,
                    "call_graph": result
                }))
            }
            CallDirection::Callees => {
                let result = store
                    .get_callees(symbol, depth)
                    .await
                    .map_err(|e| McpError::internal_error(e.to_string(), None))?;
                Ok(json!({
                    "symbol": symbol,
                    "direction": "callees",
                    "depth": depth,
                    "call_graph": result
                }))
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
                Ok(json!({
                    "symbol": symbol,
                    "direction": "both",
                    "depth": depth,
                    "callers": callers,
                    "callees": callees
                }))
            }
        }
    }

    async fn handle_find_references(&self, args: &Value) -> Result<Value, McpError> {
        use crate::symbols::SymbolStore;

        let symbol = args
            .get("symbol")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: symbol", None))?;

        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;

        let store = SymbolStore::new(self.config.clone(), &self.index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let references = store
            .find_references_to(symbol, limit)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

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

        let store = SymbolStore::new(self.config.clone(), &self.index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let definition = store
            .find_definition(symbol)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        match definition {
            Some(def) => Ok(json!({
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
            })),
            None => Ok(json!({
                "found": false,
                "symbol": symbol,
                "definition": null
            }))
        }
    }

    async fn handle_find_implementations(&self, args: &Value) -> Result<Value, McpError> {
        use crate::symbols::SymbolStore;

        let trait_name = args
            .get("trait_name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: trait_name", None))?;

        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;

        let store = SymbolStore::new(self.config.clone(), &self.index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let implementations = store
            .find_implementations(trait_name, limit)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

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

        let store = SymbolStore::new(self.config.clone(), &self.index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let impact = store
            .impact_analysis(symbol, depth)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!(impact))
    }

    async fn handle_diff_analyze(&self, args: &Value) -> Result<Value, McpError> {
        use crate::git::{GitRepo, analyze_diff_impact};

        let range = args
            .get("range")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: range", None))?;

        let include_impact = args.get("include_impact").and_then(|v| v.as_bool()).unwrap_or(true);

        let current_dir = std::env::current_dir()
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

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

        let diff = repo.diff_analyze(&base_ref, &head_ref)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        if include_impact {
            let impact = analyze_diff_impact(&self.config, &self.index_name, &diff)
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

        let current_dir = std::env::current_dir()
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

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
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_else(|| {
                // Default to recently changed files
                repo.changed_files("HEAD~50", "HEAD").unwrap_or_default()
            });

        let results = repo.blame_search_files(&search_files, query)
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
        use crate::git::{GitRepo, analyze_file_impact};

        let file = args
            .get("file")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: file", None))?;

        let current_dir = std::env::current_dir()
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        if !GitRepo::is_git_repo(&current_dir) {
            return Err(McpError::internal_error(
                "Not a git repository. Run this command from within a git repository.",
                None,
            ));
        }

        let impact = analyze_file_impact(&self.config, &self.index_name, file)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!(impact))
    }

    async fn handle_type_hierarchy(&self, args: &Value) -> Result<Value, McpError> {
        use crate::symbols::{SymbolStore, TypeHierarchyDirection};

        let type_name = args
            .get("type_name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| McpError::invalid_params("Missing required parameter: type_name", None))?;

        let direction = args
            .get("direction")
            .and_then(|v| v.as_str())
            .and_then(TypeHierarchyDirection::from_str)
            .unwrap_or(TypeHierarchyDirection::Both);

        let depth = args
            .get("depth")
            .and_then(|v| v.as_u64())
            .map(|d| d as u32)
            .unwrap_or(3);

        let store = SymbolStore::new(self.config.clone(), &self.index_name)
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

        let store = SymbolStore::new(self.config.clone(), &self.index_name)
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

        let store = SymbolStore::new(self.config.clone(), &self.index_name)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let instantiations = store
            .find_generic_instantiations(generic_type, limit)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        Ok(json!(instantiations))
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
                name: "indexer".to_string(),
                title: Some("Codebase Indexer".to_string()),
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
            "find_generic_instantiations" => self.handle_find_generic_instantiations(&args_value).await,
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

