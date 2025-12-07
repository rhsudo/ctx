use anyhow::{Context, Result};
use async_openai::{
    config::OpenAIConfig,
    types::{CreateEmbeddingRequestArgs, EmbeddingInput},
    Client,
};
use dialoguer::{Input, theme::ColorfulTheme};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub indexing: IndexingConfig,

    #[serde(default)]
    pub embedding: EmbeddingConfig,

    #[serde(default)]
    pub chat: Option<ChatConfig>,

    #[serde(default)]
    pub qdrant: QdrantConfig,

    #[serde(default)]
    pub query: QueryConfig,

    #[serde(default)]
    pub reasoning: ReasoningConfig,

    #[serde(default)]
    pub mcp: McpConfig,

    #[serde(default)]
    pub logs: LogsConfig,

    #[serde(default)]
    pub web: WebConfig,

    #[serde(default)]
    pub docs: DocsConfig,

    #[serde(default)]
    pub symbols: SymbolsConfig,

    #[serde(default)]
    pub sessions: SessionsConfig,

    #[serde(default)]
    pub pdf: PdfConfig,

    #[serde(default)]
    pub probe: ProbeConfig,
}



#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexingConfig {
    /// Chunk size in characters
    #[serde(default = "default_chunk_size")]
    pub chunk_size: usize,

    /// Overlap between chunks in characters
    #[serde(default = "default_chunk_overlap")]
    pub chunk_overlap: usize,

    /// File patterns to include
    #[serde(default = "default_file_patterns")]
    pub file_patterns: Vec<String>,

    /// Patterns to ignore
    #[serde(default = "default_ignore_patterns")]
    pub ignore_patterns: Vec<String>,

    /// Advanced indexing features configuration
    #[serde(default)]
    pub advanced: AdvancedIndexingConfig,
}

/// Advanced indexing features powered by Swiftide's tree-sitter integration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdvancedIndexingConfig {
    /// Enable AST-based code chunking using tree-sitter (Phase 1)
    /// Falls back to text chunking for unsupported languages
    #[serde(default = "default_true")]
    pub code_chunking: bool,

    /// Extract function/class references and definitions as metadata (Phase 1)
    #[serde(default = "default_true")]
    pub extract_refs_defs: bool,

    /// Generate code outline for structural context (Phase 1)
    #[serde(default = "default_true")]
    pub generate_outline: bool,

    /// Minimum file size (bytes) to generate outline (skip small files)
    #[serde(default = "default_outline_min_size")]
    pub outline_min_file_size: usize,

    /// Enable sparse embeddings for hybrid search (Phase 2)
    #[serde(default)]
    pub sparse_embeddings: bool,

    /// Enable LLM-generated Q&A pairs as metadata (Phase 3, requires LLM at index time)
    /// Creates question-answer pairs for each chunk to improve retrieval
    #[serde(default)]
    pub metadata_qa: bool,

    /// Enable LLM-generated keywords as metadata (Phase 3, requires LLM at index time)
    /// Extracts searchable keywords from each chunk
    #[serde(default)]
    pub metadata_keywords: bool,
}

impl Default for AdvancedIndexingConfig {
    fn default() -> Self {
        Self {
            code_chunking: true,
            extract_refs_defs: true,
            generate_outline: true,
            outline_min_file_size: default_outline_min_size(),
            sparse_embeddings: true,
            metadata_qa: true,
            metadata_keywords: true,
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_outline_min_size() -> usize {
    500 // Skip outline generation for files under 500 bytes
}

impl Default for IndexingConfig {
    fn default() -> Self {
        Self {
            chunk_size: default_chunk_size(),
            chunk_overlap: default_chunk_overlap(),
            file_patterns: default_file_patterns(),
            ignore_patterns: default_ignore_patterns(),
            advanced: AdvancedIndexingConfig::default(),
        }
    }
}

fn default_chunk_size() -> usize {
    // Reduce chunk size to stay within token limit of 8192 (approx. ~8000 chars)
    4000
}

fn default_chunk_overlap() -> usize {
    512
}

fn default_file_patterns() -> Vec<String> {
    vec![
        "*.rs".to_string(),
        "*.py".to_string(),
        "*.ts".to_string(),
        "*.tsx".to_string(),
        "*.js".to_string(),
        "*.jsx".to_string(),
        "*.go".to_string(),
        "*.java".to_string(),
        "*.c".to_string(),
        "*.cpp".to_string(),
        "*.h".to_string(),
        "*.hpp".to_string(),
        "*.rb".to_string(),
        "*.php".to_string(),
        "*.swift".to_string(),
        "*.kt".to_string(),
        "*.scala".to_string(),
        "*.md".to_string(),
        "*.txt".to_string(),
        "*.json".to_string(),
        "*.yaml".to_string(),
        "*.yml".to_string(),
        "*.toml".to_string(),
        "*.pdf".to_string(),
    ]
}

fn default_ignore_patterns() -> Vec<String> {
    vec![
        "target/".to_string(),
        "node_modules/".to_string(),
        ".git/".to_string(),
        ".svn/".to_string(),
        "__pycache__/".to_string(),
        "*.pyc".to_string(),
        ".venv/".to_string(),
        "venv/".to_string(),
        "dist/".to_string(),
        "build/".to_string(),
        ".idea/".to_string(),
        ".vscode/".to_string(),
        "*.lock".to_string(),
        "package-lock.json".to_string(),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub enum EmbeddingProvider {
    /// Use OpenAI-compatible API for embeddings
    #[default]
    #[serde(rename = "openai")]
    OpenAI,
    /// Use FastEmbed for local embeddings (no API required)
    #[serde(rename = "fastembed")]
    FastEmbed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddingConfig {
    /// Embedding provider: "openai" or "fastembed"
    #[serde(default)]
    pub provider: EmbeddingProvider,

    /// Model name for embeddings
    #[serde(default = "default_embedding_model")]
    pub model: String,

    /// API base URL for OpenAI-compatible APIs (e.g., Ollama, LM Studio, vLLM)
    /// If not set, uses OpenAI's default API
    #[serde(default)]
    pub api_base: Option<String>,

    /// API key (can also be set via OPENAI_API_KEY env var)
    /// For local endpoints that don't require auth, set to any non-empty value
    #[serde(default)]
    pub api_key: Option<String>,

    /// Vector dimensions for the embedding model
    /// Common values: 1536 (OpenAI), 768 (many local models), 384 (smaller models)
    #[serde(default = "default_vector_size")]
    pub vector_size: u64,

    /// FastEmbed model name (used when provider is "fastembed")
    /// Default: "BAAI/bge-small-en-v1.5" (384 dimensions)
    #[serde(default = "default_fastembed_model")]
    pub fastembed_model: String,

    /// Maximum batch size for embedding requests
    /// Default: 100 (safe for embed-rerank compatibility)
    /// Set higher for servers that support larger batches (e.g., 256 for OpenAI)
    #[serde(default = "default_batch_size")]
    pub batch_size: usize,

    /// Reranking configuration
    #[serde(default)]
    pub rerank: RerankConfig,
}

impl Default for EmbeddingConfig {
    fn default() -> Self {
        Self {
            provider: EmbeddingProvider::default(),
            model: default_embedding_model(),
            api_base: None,
            api_key: None,
            vector_size: default_vector_size(),
            fastembed_model: default_fastembed_model(),
            batch_size: default_batch_size(),
            rerank: RerankConfig::default(),
        }
    }
}

fn default_embedding_model() -> String {
    "text-embedding-3-small".to_string()
}

fn default_vector_size() -> u64 {
    4096
}

fn default_fastembed_model() -> String {
    "BAAI/bge-small-en-v1.5".to_string()
}

fn default_batch_size() -> usize {
    100 // Conservative default for embed-rerank compatibility
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub enum RerankProvider {
    /// OpenAI-compatible rerank endpoint (/v1/rerank or /v1/openai/rerank)
    #[serde(rename = "openai-compatible")]
    OpenAICompatible,
    /// Native embed-rerank endpoint (/api/v1/rerank)
    #[serde(rename = "native")]
    Native,
    /// Auto-detect: try OpenAI-compatible first, fallback to native
    #[default]
    #[serde(rename = "auto")]
    Auto,
    /// Reranking disabled
    #[serde(rename = "disabled")]
    Disabled,
}

/// Reranking configuration for improving search result quality
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RerankConfig {
    /// Enable reranking feature
    #[serde(default)]
    pub enabled: bool,

    /// Reranking provider type
    #[serde(default)]
    pub provider: RerankProvider,

    /// API base URL for rerank service
    /// If not set, uses embedding API base
    #[serde(default)]
    pub api_base: Option<String>,

    /// Model name for reranking (server-configured if "default")
    #[serde(default = "default_rerank_model")]
    pub model: String,

    /// Maximum number of results to return after reranking
    #[serde(default = "default_rerank_top_k")]
    pub top_k: usize,

    /// Minimum score threshold (0.0-1.0)
    /// Results below this score are filtered out
    #[serde(default = "default_rerank_score_threshold")]
    pub score_threshold: f64,

    /// Request timeout in seconds
    #[serde(default = "default_rerank_timeout_secs")]
    pub timeout_secs: u64,
}

impl Default for RerankConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: RerankProvider::default(),
            api_base: None,
            model: default_rerank_model(),
            top_k: default_rerank_top_k(),
            score_threshold: default_rerank_score_threshold(),
            timeout_secs: default_rerank_timeout_secs(),
        }
    }
}

fn default_rerank_model() -> String {
    "default".to_string()
}

fn default_rerank_top_k() -> usize {
    20
}

fn default_rerank_score_threshold() -> f64 {
    0.0
}

fn default_rerank_timeout_secs() -> u64 {
    30
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatConfig {
    /// Model name for chat completions
    #[serde(default = "default_chat_model")]
    pub model: String,

    /// API base URL for OpenAI-compatible APIs
    /// If not set, uses OpenAI's default API
    #[serde(default)]
    pub api_base: Option<String>,

    /// API key (can also be set via OPENAI_API_KEY env var)
    #[serde(default)]
    pub api_key: Option<String>,

    /// Maximum iterations for the internal search loop
    #[serde(default = "default_max_iterations")]
    pub max_iterations: usize,
}

impl Default for ChatConfig {
    fn default() -> Self {
        Self {
            model: default_chat_model(),
            api_base: None,
            api_key: None,
            max_iterations: default_max_iterations(),
        }
    }
}

fn default_chat_model() -> String {
    "gpt-4o-mini".to_string()
}

fn default_max_iterations() -> usize {
    5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QdrantConfig {
    /// Qdrant server URL
    #[serde(default = "default_qdrant_url")]
    pub url: String,

    /// Collection name prefix
    #[serde(default = "default_collection_prefix")]
    pub collection_prefix: String,
}

/// Query/search configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryConfig {
    /// Enable hybrid search combining semantic (dense vectors) + lexical (probe)
    /// Uses RRF to merge results from both search types
    #[serde(default)]
    pub hybrid_search: bool,

    /// Advanced query transformations configuration (Phase 3)
    #[serde(default)]
    pub advanced: AdvancedQueryConfig,

    /// Per-workflow reranking toggles
    #[serde(default)]
    pub rerank: RerankWorkflowConfig,
}

impl Default for QueryConfig {
    fn default() -> Self {
        Self {
            hybrid_search: true,
            advanced: AdvancedQueryConfig::default(),
            rerank: RerankWorkflowConfig::default(),
        }
    }
}

/// Rerank workflow types for per-workflow control
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RerankWorkflow {
    /// Codebase search workflow
    CodebaseSearch,
    /// Documentation search workflow
    DocsSearch,
    /// Web research workflow
    WebResearch,
}

/// Per-workflow reranking control
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RerankWorkflowConfig {
    /// Enable reranking for codebase search
    #[serde(default = "default_true")]
    pub codebase_search: bool,

    /// Enable reranking for documentation search
    #[serde(default = "default_true")]
    pub docs_search: bool,

    /// Enable reranking for web research
    #[serde(default = "default_true")]
    pub web_research: bool,
}

impl Default for RerankWorkflowConfig {
    fn default() -> Self {
        Self {
            codebase_search: true,
            docs_search: true,
            web_research: true,
        }
    }
}

/// Advanced query transformation features (Phase 3)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdvancedQueryConfig {
    /// Enable sub-question generation for complex queries (requires LLM)
    /// Breaks down complex questions into simpler sub-queries
    #[serde(default)]
    pub subquestions: bool,

    /// Enable HyDE (Hypothetical Document Embeddings) transformation (requires LLM)
    /// Generates hypothetical code snippets to improve retrieval
    #[serde(default)]
    pub hyde: bool,

    /// Enable response summarization (requires LLM)
    /// Summarizes retrieved context before answering
    #[serde(default)]
    pub summarize_context: bool,
}

impl Default for AdvancedQueryConfig {
    fn default() -> Self {
        Self {
            subquestions: true,
            hyde: true,
            summarize_context: true,
        }
    }
}

/// RAG reasoning pipeline configuration (Phase 4)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReasoningConfig {
    /// Enable RAG answer generation for ask_codebase
    #[serde(default)]
    pub enabled: bool,

    /// Model to use for reasoning/answer generation
    /// If not set, uses the chat model
    #[serde(default)]
    pub prompt_model: Option<String>,

    /// Maximum number of context chunks to include in reasoning
    #[serde(default = "default_max_context_chunks")]
    pub max_context_chunks: usize,

    /// Maximum token budget for context (approximate)
    #[serde(default = "default_max_context_tokens")]
    pub max_context_tokens: usize,

    /// Custom system prompt for answer generation
    #[serde(default)]
    pub system_prompt: Option<String>,
}

impl Default for ReasoningConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            prompt_model: None,
            max_context_chunks: default_max_context_chunks(),
            max_context_tokens: default_max_context_tokens(),
            system_prompt: None,
        }
    }
}

fn default_max_context_chunks() -> usize {
    10
}

fn default_max_context_tokens() -> usize {
    8000
}

impl Default for QdrantConfig {
    fn default() -> Self {
        Self {
            url: default_qdrant_url(),
            collection_prefix: default_collection_prefix(),
        }
    }
}

fn default_qdrant_url() -> String {
    "http://localhost:6334".to_string()
}

fn default_collection_prefix() -> String {
    "indexer".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpConfig {
    /// Default transport: "stdio" or "sse"
    #[serde(default = "default_transport")]
    pub transport: String,

    /// SSE server port
    #[serde(default = "default_sse_port")]
    pub sse_port: u16,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            transport: default_transport(),
            sse_port: default_sse_port(),
        }
    }
}

fn default_transport() -> String {
    "stdio".to_string()
}

fn default_sse_port() -> u16 {
    8080
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogsConfig {
    /// Custom timestamp formats to try when parsing logs
    #[serde(default = "default_timestamp_formats")]
    pub timestamp_formats: Vec<String>,

    /// File extensions to consider as log files
    #[serde(default = "default_log_extensions")]
    pub log_extensions: Vec<String>,

    /// Collection prefix for log indexes (separate from code indexes)
    #[serde(default = "default_log_collection_prefix")]
    pub collection_prefix: String,
}

impl Default for LogsConfig {
    fn default() -> Self {
        Self {
            timestamp_formats: default_timestamp_formats(),
            log_extensions: default_log_extensions(),
            collection_prefix: default_log_collection_prefix(),
        }
    }
}

fn default_timestamp_formats() -> Vec<String> {
    vec![
        "%Y-%m-%dT%H:%M:%S%.fZ".to_string(),
        "%Y-%m-%dT%H:%M:%S%.f%:z".to_string(),
        "%Y-%m-%dT%H:%M:%S%:z".to_string(),
        "%Y-%m-%dT%H:%M:%SZ".to_string(),
        "%Y-%m-%d %H:%M:%S%.f".to_string(),
        "%Y-%m-%d %H:%M:%S".to_string(),
        "%d/%b/%Y:%H:%M:%S %z".to_string(),
        "%b %d %H:%M:%S".to_string(),
    ]
}

fn default_log_extensions() -> Vec<String> {
    vec![
        "log".to_string(),
        "txt".to_string(),
        "json".to_string(),
        "jsonl".to_string(),
    ]
}

fn default_log_collection_prefix() -> String {
    "indexer_logs".to_string()
}

/// Web search and research configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebConfig {
    /// SearXNG API URL
    #[serde(default = "default_searxng_url")]
    pub searxng_url: String,

    /// Crawl4AI API URL
    #[serde(default = "default_crawl4ai_url")]
    pub crawl4ai_url: String,

    /// Maximum results per search query
    #[serde(default = "default_max_results_per_query")]
    pub max_results_per_query: usize,

    /// Maximum concurrent crawls
    #[serde(default = "default_max_concurrent_crawls")]
    pub max_concurrent_crawls: usize,

    /// Crawl timeout in seconds
    #[serde(default = "default_crawl_timeout_secs")]
    pub crawl_timeout_secs: u64,

    /// Minimum relevance score threshold
    #[serde(default = "default_relevance_threshold")]
    pub relevance_threshold: f64,

    /// Search-specific configuration
    #[serde(default)]
    pub search: WebSearchConfig,

    /// Research-specific configuration
    #[serde(default)]
    pub research: WebResearchConfig,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            searxng_url: default_searxng_url(),
            crawl4ai_url: default_crawl4ai_url(),
            max_results_per_query: default_max_results_per_query(),
            max_concurrent_crawls: default_max_concurrent_crawls(),
            crawl_timeout_secs: default_crawl_timeout_secs(),
            relevance_threshold: default_relevance_threshold(),
            search: WebSearchConfig::default(),
            research: WebResearchConfig::default(),
        }
    }
}

/// Configuration for web search command
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSearchConfig {
    /// Default search categories (used when smart_categories is disabled)
    #[serde(default = "default_search_categories")]
    pub default_categories: Vec<String>,

    /// Maximum queries for search mode
    #[serde(default = "default_search_max_queries")]
    pub max_queries: usize,

    /// Use LLM to intelligently select search categories based on query
    #[serde(default = "default_smart_categories")]
    pub smart_categories: bool,

    /// Enable streaming LLM responses (displays output as it's generated)
    #[serde(default = "default_streaming")]
    pub streaming: bool,
}

impl Default for WebSearchConfig {
    fn default() -> Self {
        Self {
            default_categories: default_search_categories(),
            max_queries: default_search_max_queries(),
            smart_categories: default_smart_categories(),
            streaming: default_streaming(),
        }
    }
}

/// Configuration for web research command
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebResearchConfig {
    /// Maximum queries for research mode
    #[serde(default = "default_research_max_queries")]
    pub max_queries: usize,

    /// Maximum iterations for research
    #[serde(default = "default_research_max_iterations")]
    pub max_iterations: usize,

    /// Coverage threshold to stop iteration (0.0-1.0)
    #[serde(default = "default_coverage_threshold")]
    pub coverage_threshold: f64,
}

impl Default for WebResearchConfig {
    fn default() -> Self {
        Self {
            max_queries: default_research_max_queries(),
            max_iterations: default_research_max_iterations(),
            coverage_threshold: default_coverage_threshold(),
        }
    }
}

fn default_searxng_url() -> String {
    "http://localhost:8080".to_string()
}

fn default_crawl4ai_url() -> String {
    "http://localhost:11235".to_string()
}

fn default_max_results_per_query() -> usize {
    10
}

fn default_max_concurrent_crawls() -> usize {
    5
}

fn default_crawl_timeout_secs() -> u64 {
    30
}

fn default_relevance_threshold() -> f64 {
    0.3
}

fn default_search_categories() -> Vec<String> {
    vec!["general".to_string()]
}

fn default_search_max_queries() -> usize {
    3
}

fn default_smart_categories() -> bool {
    false
}

fn default_streaming() -> bool {
    true
}

fn default_research_max_queries() -> usize {
    8
}

fn default_research_max_iterations() -> usize {
    5
}

fn default_coverage_threshold() -> f64 {
    0.8
}

/// Documentation knowledge base configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocsConfig {
    /// Chunk size in characters for documentation (larger than code)
    #[serde(default = "default_docs_chunk_size")]
    pub chunk_size: usize,

    /// Overlap between chunks in characters
    #[serde(default = "default_docs_chunk_overlap")]
    pub chunk_overlap: usize,

    /// Maximum pages to crawl for URL mode
    #[serde(default = "default_docs_max_pages")]
    pub max_pages: usize,

    /// File patterns for local documentation discovery
    #[serde(default = "default_docs_file_patterns")]
    pub file_patterns: Vec<String>,

    /// URL path patterns to include (for filtering sitemap URLs)
    #[serde(default = "default_docs_include_paths")]
    pub include_paths: Vec<String>,

    /// URL path patterns to exclude
    #[serde(default = "default_docs_exclude_paths")]
    pub exclude_paths: Vec<String>,

    /// Collection prefix for documentation indexes
    #[serde(default = "default_docs_collection_prefix")]
    pub collection_prefix: String,
}

impl Default for DocsConfig {
    fn default() -> Self {
        Self {
            chunk_size: default_docs_chunk_size(),
            chunk_overlap: default_docs_chunk_overlap(),
            max_pages: default_docs_max_pages(),
            file_patterns: default_docs_file_patterns(),
            include_paths: default_docs_include_paths(),
            exclude_paths: default_docs_exclude_paths(),
            collection_prefix: default_docs_collection_prefix(),
        }
    }
}

fn default_docs_chunk_size() -> usize {
    4096
}

fn default_docs_chunk_overlap() -> usize {
    500
}

fn default_docs_max_pages() -> usize {
    500
}

fn default_docs_file_patterns() -> Vec<String> {
    vec![
        "*.md".to_string(),
        "*.mdx".to_string(),
        "*.txt".to_string(),
        "*.rst".to_string(),
        "*.html".to_string(),
        "*.htm".to_string(),
    ]
}

fn default_docs_include_paths() -> Vec<String> {
    vec![
        "/docs/".to_string(),
        "/documentation/".to_string(),
        "/guide/".to_string(),
        "/api/".to_string(),
        "/reference/".to_string(),
        "/tutorial/".to_string(),
        "/manual/".to_string(),
        "/openspec/".to_string(),
        "/specs/".to_string(),
    ]
}

fn default_docs_exclude_paths() -> Vec<String> {
    vec![
        "/blog/".to_string(),
        "/news/".to_string(),
        "/changelog/".to_string(),
        "/releases/".to_string(),
    ]
}

fn default_docs_collection_prefix() -> String {
    "indexer_docs".to_string()
}

/// Symbol index configuration for code intelligence features
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolsConfig {
    /// Enable symbol extraction during indexing
    #[serde(default = "default_true")]
    pub enabled: bool,

    /// Extract function/method call relationships (Phase 2)
    #[serde(default = "default_true")]
    pub extract_calls: bool,

    /// Extract type hierarchy relationships (Phase 4)
    #[serde(default = "default_true")]
    pub extract_types: bool,

    /// Collection suffix for symbol indexes
    #[serde(default = "default_symbols_collection_suffix")]
    pub collection_suffix: String,
}

impl Default for SymbolsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            extract_calls: true,
            extract_types: true,
            collection_suffix: default_symbols_collection_suffix(),
        }
    }
}

fn default_symbols_collection_suffix() -> String {
    "symbols".to_string()
}

/// Session memory configuration for maintaining context across tool calls
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionsConfig {
    /// Enable session memory feature
    #[serde(default = "default_true")]
    pub enabled: bool,

    /// Session time-to-live in minutes (sessions expire after this time of inactivity)
    #[serde(default = "default_session_ttl_minutes")]
    pub ttl_minutes: u64,

    /// Maximum number of search history entries to keep per session
    #[serde(default = "default_session_max_history")]
    pub max_history: usize,

    /// Directory for CLI session persistence (None = in-memory only)
    #[serde(default)]
    pub persistence_dir: Option<String>,
}

impl Default for SessionsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            ttl_minutes: default_session_ttl_minutes(),
            max_history: default_session_max_history(),
            persistence_dir: None,
        }
    }
}

fn default_session_ttl_minutes() -> u64 {
    60 // 1 hour
}

fn default_session_max_history() -> usize {
    100
}

/// PDF indexing configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PdfConfig {
    /// Enable PDF file indexing
    #[serde(default = "default_true")]
    pub enabled: bool,

    /// Capture PDF page images during indexing
    #[serde(default)]
    pub capture_images: bool,

    /// DPI for rendered page images (default: 150)
    #[serde(default = "default_pdf_image_dpi")]
    pub image_dpi: u32,

    /// Format for page images (png or jpeg)
    #[serde(default = "default_pdf_image_format")]
    pub image_format: String,

    /// Directory to store rendered page images
    /// Default: ~/.indexer/pdf_images
    #[serde(default = "default_pdf_image_dir")]
    pub image_dir: String,
}

impl Default for PdfConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            capture_images: true,
            image_dpi: default_pdf_image_dpi(),
            image_format: default_pdf_image_format(),
            image_dir: default_pdf_image_dir(),
        }
    }
}

fn default_pdf_image_dpi() -> u32 {
    150
}

fn default_pdf_image_format() -> String {
    "png".to_string()
}

fn default_pdf_image_dir() -> String {
    "~/.indexer/pdf_images".to_string()
}

/// Probe integration configuration for hybrid search and AST queries
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeConfig {
    /// Enable probe integration (default: true if probe binary is available)
    #[serde(default = "default_true")]
    pub enabled: bool,

    /// Enable hybrid search by default (combines semantic + lexical)
    #[serde(default)]
    pub hybrid_default: bool,

    /// RRF constant for hybrid search ranking (default: 60)
    /// Higher values give more weight to lower-ranked results
    #[serde(default = "default_rrf_k")]
    pub rrf_k: u32,

    /// Use pre-filtering to narrow file candidates before semantic search
    /// Can improve performance on large codebases
    #[serde(default)]
    pub prefilter_files: bool,

    /// Maximum files to consider during pre-filtering
    #[serde(default = "default_prefilter_limit")]
    pub prefilter_limit: usize,
}

impl Default for ProbeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hybrid_default: true,
            rrf_k: default_rrf_k(),
            prefilter_files: true,
            prefilter_limit: default_prefilter_limit(),
        }
    }
}

fn default_rrf_k() -> u32 {
    60
}

fn default_prefilter_limit() -> usize {
    100
}

impl Config {
    /// Load configuration from file, falling back to defaults
    pub fn load(path: Option<&Path>) -> Result<Self> {
        // Try explicit path first
        if let Some(p) = path {
            if p.exists() {
                let content = std::fs::read_to_string(p)?;
                return Ok(toml::from_str(&content)?);
            }
        }

        // Try default locations (home config first, then local, then XDG)
        let default_paths = [
            home_config_path(),
            Some(PathBuf::from("indexer.toml")),
            Some(PathBuf::from(".indexer.toml")),
            dirs_config_path(),
        ];

        for p in default_paths.into_iter().flatten() {
            if p.exists() {
                let content = std::fs::read_to_string(&p)?;
                tracing::info!("Loaded config from {}", p.display());
                return Ok(toml::from_str(&content)?);
            }
        }

        // Fall back to defaults
        tracing::debug!("Using default configuration");
        Ok(Self::default())
    }

    /// Check if embeddings are properly configured (api_base must be set for local models)
    pub fn is_embeddings_configured(&self) -> bool {
        match self.embedding.provider {
            EmbeddingProvider::FastEmbed => {
                // FastEmbed requires no external configuration
                true
            }
            EmbeddingProvider::OpenAI => {
                // If using OpenAI default (no api_base), check for API key
                if self.embedding.api_base.is_none() {
                    return self.embedding.api_key.is_some()
                        || std::env::var("OPENAI_API_KEY").is_ok();
                }
                // If custom api_base is set, we're configured
                true
            }
        }
    }

    /// Check if chat is properly configured for ask_codebase
    pub fn is_chat_configured(&self) -> bool {
        if let Some(ref chat) = self.chat {
            // If using OpenAI default (no api_base), check for API key
            if chat.api_base.is_none() {
                return chat.api_key.is_some() || std::env::var("OPENAI_API_KEY").is_ok();
            }
            // If custom api_base is set, we're configured
            true
        } else {
            false
        }
    }

    /// Check if reranking is enabled and properly configured
    ///
    /// Returns true if:
    /// - Reranking is enabled in config
    /// - API base URL is configured (either in rerank config or embedding config)
    /// - Provider is not explicitly disabled
    ///
    /// This is a structural validation only - does not perform network checks.
    pub fn is_rerank_server_configured(&self) -> bool {
        // Check if reranking is enabled
        if !self.embedding.rerank.enabled {
            return false;
        }

        // Check if provider is explicitly disabled
        if self.embedding.rerank.provider == RerankProvider::Disabled {
            return false;
        }

        // Check if we have an API base URL (either in rerank config or embedding config)
        let has_api_base = self.embedding.rerank.api_base.is_some()
            || self.embedding.api_base.is_some();

        // Validate URL format if present
        if let Some(ref url_str) = self.embedding.rerank.api_base {
            // Simple URL validation - check for scheme and host
            if !url_str.starts_with("http://") && !url_str.starts_with("https://") {
                return false;
            }
        }

        has_api_base
    }

    /// Check if reranking is enabled for a specific workflow
    pub fn is_rerank_enabled_for_workflow(&self, workflow: RerankWorkflow) -> bool {
        if !self.is_rerank_server_configured() {
            return false;
        }

        match workflow {
            RerankWorkflow::CodebaseSearch => self.query.rerank.codebase_search,
            RerankWorkflow::DocsSearch => self.query.rerank.docs_search,
            RerankWorkflow::WebResearch => self.query.rerank.web_research,
        }
    }

    /// Prompt user for embeddings configuration interactively
    pub fn prompt_embeddings_config(&mut self) -> Result<()> {
        let theme = ColorfulTheme::default();

        println!("\n🔧 Embeddings Configuration\n");

        let api_base: String = Input::with_theme(&theme)
            .with_prompt("Embeddings API base URL")
            .default("http://localhost:11434/v1".to_string())
            .interact_text()?;

        let model: String = Input::with_theme(&theme)
            .with_prompt("Embedding model name")
            .default("nomic-embed-text".to_string())
            .interact_text()?;

        self.embedding.api_base = Some(api_base);
        self.embedding.model = model;

        Ok(())
    }

    /// Prompt user for Qdrant configuration interactively
    pub fn prompt_qdrant_config(&mut self) -> Result<()> {
        let theme = ColorfulTheme::default();

        println!("\n🔧 Qdrant Configuration\n");

        let url: String = Input::with_theme(&theme)
            .with_prompt("Qdrant server URL")
            .default(self.qdrant.url.clone())
            .interact_text()?;

        let collection_prefix: String = Input::with_theme(&theme)
            .with_prompt("Collection prefix")
            .default(self.qdrant.collection_prefix.clone())
            .interact_text()?;

        self.qdrant.url = url;
        self.qdrant.collection_prefix = collection_prefix;

        Ok(())
    }

    /// Prompt user for chat/LLM configuration interactively
    pub fn prompt_chat_config(&mut self) -> Result<()> {
        let theme = ColorfulTheme::default();

        println!("\n🔧 Chat/LLM Configuration\n");

        let api_base: String = Input::with_theme(&theme)
            .with_prompt("Chat API base URL")
            .default("http://localhost:11434/v1".to_string())
            .interact_text()?;

        let model: String = Input::with_theme(&theme)
            .with_prompt("Chat model name")
            .default("llama3.2".to_string())
            .interact_text()?;

        let chat = self.chat.get_or_insert_with(ChatConfig::default);
        chat.api_base = Some(api_base);
        chat.model = model;

        Ok(())
    }

    /// Detect vector size by calling the embeddings API with a test string
    pub async fn detect_vector_size(&mut self) -> Result<()> {
        let client = self.create_openai_client();

        println!("🔍 Detecting vector size from embedding model...");

        let request = CreateEmbeddingRequestArgs::default()
            .model(&self.embedding.model)
            .input(EmbeddingInput::String("test".to_string()))
            .build()?;

        let response = client
            .embeddings()
            .create(request)
            .await
            .context("Failed to call embeddings API - check your API base URL and model name")?;

        let embedding = response
            .data
            .into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("No embedding returned from API"))?;

        let vector_size = embedding.embedding.len() as u64;
        self.embedding.vector_size = vector_size;

        println!("✓ Detected vector size: {}", vector_size);

        Ok(())
    }

    /// Save configuration to ~/.indexer.toml (the default global location)
    pub fn save(&self) -> Result<PathBuf> {
        let path = home_config_path()
            .unwrap_or_else(|| PathBuf::from("indexer.toml"));
        self.save_to(path)
    }

    /// Save configuration to a specified path
    pub fn save_to(&self, path: PathBuf) -> Result<PathBuf> {
        let content = toml::to_string_pretty(self)?;
        std::fs::write(&path, &content)?;
        println!("✓ Configuration saved to {}", path.display());
        Ok(path)
    }

    /// Create OpenAI client with current configuration
    fn create_openai_client(&self) -> Client<OpenAIConfig> {
        let mut config_builder = OpenAIConfig::default();

        if let Some(ref api_base) = self.embedding.api_base {
            config_builder = config_builder.with_api_base(api_base);
        }

        if let Some(ref api_key) = self.embedding.api_key {
            config_builder = config_builder.with_api_key(api_key);
        }

        Client::with_config(config_builder)
    }

    /// Get a config value by dot-notation key (e.g., "embedding.model")
    pub fn get(&self, key: &str) -> Option<String> {
        match key {
            "embedding.provider" => Some(match self.embedding.provider {
                EmbeddingProvider::OpenAI => "openai".to_string(),
                EmbeddingProvider::FastEmbed => "fastembed".to_string(),
            }),
            "embedding.model" => Some(self.embedding.model.clone()),
            "embedding.api_base" => self.embedding.api_base.clone(),
            "embedding.api_key" => self.embedding.api_key.clone(),
            "embedding.vector_size" => Some(self.embedding.vector_size.to_string()),
            "embedding.fastembed_model" => Some(self.embedding.fastembed_model.clone()),
            "chat.model" => self.chat.as_ref().map(|c| c.model.clone()),
            "chat.api_base" => self.chat.as_ref().and_then(|c| c.api_base.clone()),
            "chat.api_key" => self.chat.as_ref().and_then(|c| c.api_key.clone()),
            "chat.max_iterations" => self.chat.as_ref().map(|c| c.max_iterations.to_string()),
            "qdrant.url" => Some(self.qdrant.url.clone()),
            "qdrant.collection_prefix" => Some(self.qdrant.collection_prefix.clone()),
            "indexing.chunk_size" => Some(self.indexing.chunk_size.to_string()),
            "indexing.chunk_overlap" => Some(self.indexing.chunk_overlap.to_string()),
            "mcp.transport" => Some(self.mcp.transport.clone()),
            "mcp.sse_port" => Some(self.mcp.sse_port.to_string()),
            "logs.collection_prefix" => Some(self.logs.collection_prefix.clone()),
            // Rerank config getters
            "embedding.batch_size" => Some(self.embedding.batch_size.to_string()),
            "embedding.rerank.enabled" => Some(self.embedding.rerank.enabled.to_string()),
            "embedding.rerank.provider" => Some(match self.embedding.rerank.provider {
                RerankProvider::OpenAICompatible => "openai-compatible".to_string(),
                RerankProvider::Native => "native".to_string(),
                RerankProvider::Auto => "auto".to_string(),
                RerankProvider::Disabled => "disabled".to_string(),
            }),
            "embedding.rerank.api_base" => self.embedding.rerank.api_base.clone(),
            "embedding.rerank.model" => Some(self.embedding.rerank.model.clone()),
            "embedding.rerank.top_k" => Some(self.embedding.rerank.top_k.to_string()),
            "embedding.rerank.score_threshold" => Some(self.embedding.rerank.score_threshold.to_string()),
            "embedding.rerank.timeout_secs" => Some(self.embedding.rerank.timeout_secs.to_string()),
            // Workflow rerank config getters
            "query.rerank.codebase_search" => Some(self.query.rerank.codebase_search.to_string()),
            "query.rerank.docs_search" => Some(self.query.rerank.docs_search.to_string()),
            "query.rerank.web_research" => Some(self.query.rerank.web_research.to_string()),
            _ => None,
        }
    }

    /// Set a config value by dot-notation key (e.g., "embedding.model")
    pub fn set(&mut self, key: &str, value: &str) -> Result<()> {
        match key {
            "embedding.provider" => {
                self.embedding.provider = match value.to_lowercase().as_str() {
                    "openai" => EmbeddingProvider::OpenAI,
                    "fastembed" => EmbeddingProvider::FastEmbed,
                    _ => anyhow::bail!("Invalid provider: must be 'openai' or 'fastembed'"),
                }
            }
            "embedding.model" => self.embedding.model = value.to_string(),
            "embedding.api_base" => self.embedding.api_base = Some(value.to_string()),
            "embedding.api_key" => self.embedding.api_key = Some(value.to_string()),
            "embedding.vector_size" => {
                self.embedding.vector_size = value
                    .parse()
                    .context("Invalid vector_size: must be a positive integer")?
            }
            "embedding.fastembed_model" => self.embedding.fastembed_model = value.to_string(),
            "chat.model" => {
                self.chat.get_or_insert_with(ChatConfig::default).model = value.to_string()
            }
            "chat.api_base" => {
                self.chat.get_or_insert_with(ChatConfig::default).api_base =
                    Some(value.to_string())
            }
            "chat.api_key" => {
                self.chat.get_or_insert_with(ChatConfig::default).api_key = Some(value.to_string())
            }
            "chat.max_iterations" => {
                self.chat
                    .get_or_insert_with(ChatConfig::default)
                    .max_iterations = value
                    .parse()
                    .context("Invalid max_iterations: must be a positive integer")?
            }
            "qdrant.url" => self.qdrant.url = value.to_string(),
            "qdrant.collection_prefix" => self.qdrant.collection_prefix = value.to_string(),
            "indexing.chunk_size" => {
                self.indexing.chunk_size = value
                    .parse()
                    .context("Invalid chunk_size: must be a positive integer")?
            }
            "indexing.chunk_overlap" => {
                self.indexing.chunk_overlap = value
                    .parse()
                    .context("Invalid chunk_overlap: must be a positive integer")?
            }
            "mcp.transport" => self.mcp.transport = value.to_string(),
            "mcp.sse_port" => {
                self.mcp.sse_port = value
                    .parse()
                    .context("Invalid sse_port: must be a valid port number")?
            }
            "logs.collection_prefix" => self.logs.collection_prefix = value.to_string(),
            // Rerank config setters
            "embedding.batch_size" => {
                self.embedding.batch_size = value
                    .parse()
                    .context("Invalid batch_size: must be a positive integer")?
            }
            "embedding.rerank.enabled" => {
                self.embedding.rerank.enabled = value
                    .parse()
                    .context("Invalid enabled: must be 'true' or 'false'")?
            }
            "embedding.rerank.provider" => {
                self.embedding.rerank.provider = match value.to_lowercase().as_str() {
                    "openai-compatible" => RerankProvider::OpenAICompatible,
                    "native" => RerankProvider::Native,
                    "auto" => RerankProvider::Auto,
                    "disabled" => RerankProvider::Disabled,
                    _ => anyhow::bail!("Invalid provider: must be 'openai-compatible', 'native', 'auto', or 'disabled'"),
                }
            }
            "embedding.rerank.api_base" => self.embedding.rerank.api_base = Some(value.to_string()),
            "embedding.rerank.model" => self.embedding.rerank.model = value.to_string(),
            "embedding.rerank.top_k" => {
                self.embedding.rerank.top_k = value
                    .parse()
                    .context("Invalid top_k: must be a positive integer")?
            }
            "embedding.rerank.score_threshold" => {
                self.embedding.rerank.score_threshold = value
                    .parse()
                    .context("Invalid score_threshold: must be a float between 0.0 and 1.0")?
            }
            "embedding.rerank.timeout_secs" => {
                self.embedding.rerank.timeout_secs = value
                    .parse()
                    .context("Invalid timeout_secs: must be a positive integer")?
            }
            // Workflow rerank config setters
            "query.rerank.codebase_search" => {
                self.query.rerank.codebase_search = value
                    .parse()
                    .context("Invalid codebase_search: must be 'true' or 'false'")?
            }
            "query.rerank.docs_search" => {
                self.query.rerank.docs_search = value
                    .parse()
                    .context("Invalid docs_search: must be 'true' or 'false'")?
            }
            "query.rerank.web_research" => {
                self.query.rerank.web_research = value
                    .parse()
                    .context("Invalid web_research: must be 'true' or 'false'")?
            }
            _ => anyhow::bail!("Unknown config key: {}", key),
        }
        Ok(())
    }

    /// Display the full configuration as TOML
    pub fn display(&self) -> Result<String> {
        Ok(toml::to_string_pretty(self)?)
    }

    /// Apply init command options to configuration
    /// Returns true if embeddings were fully configured (api_base set via CLI or env)
    pub fn apply_init_options(&mut self, options: &InitOptions) -> bool {
        let mut embeddings_from_cli_or_env = false;

        // Apply embedding options: CLI > env var > existing
        if let Some(ref api_base) = options.embedding_api_base {
            self.embedding.api_base = Some(api_base.clone());
            embeddings_from_cli_or_env = true;
        } else if let Ok(api_base) = std::env::var("INDEXER_EMBEDDING_API_BASE") {
            self.embedding.api_base = Some(api_base);
            embeddings_from_cli_or_env = true;
        }

        if let Some(ref model) = options.embedding_model {
            self.embedding.model = model.clone();
        } else if let Ok(model) = std::env::var("INDEXER_EMBEDDING_MODEL") {
            self.embedding.model = model;
        }

        if let Some(ref api_key) = options.embedding_api_key {
            self.embedding.api_key = Some(api_key.clone());
        } else if let Ok(api_key) = std::env::var("INDEXER_EMBEDDING_API_KEY") {
            self.embedding.api_key = Some(api_key);
        }

        // Apply qdrant options: CLI > env var > existing
        if let Some(ref url) = options.qdrant_url {
            self.qdrant.url = url.clone();
        } else if let Ok(url) = std::env::var("INDEXER_QDRANT_URL") {
            self.qdrant.url = url;
        }

        if let Some(ref prefix) = options.qdrant_collection_prefix {
            self.qdrant.collection_prefix = prefix.clone();
        } else if let Ok(prefix) = std::env::var("INDEXER_QDRANT_COLLECTION_PREFIX") {
            self.qdrant.collection_prefix = prefix;
        }

        // Apply chat options: CLI > env var > existing
        let has_chat_options = options.chat_api_base.is_some()
            || options.chat_model.is_some()
            || options.chat_api_key.is_some()
            || std::env::var("INDEXER_CHAT_API_BASE").is_ok()
            || std::env::var("INDEXER_CHAT_MODEL").is_ok()
            || std::env::var("INDEXER_CHAT_API_KEY").is_ok();

        if has_chat_options {
            let chat = self.chat.get_or_insert_with(ChatConfig::default);

            if let Some(ref api_base) = options.chat_api_base {
                chat.api_base = Some(api_base.clone());
            } else if let Ok(api_base) = std::env::var("INDEXER_CHAT_API_BASE") {
                chat.api_base = Some(api_base);
            }

            if let Some(ref model) = options.chat_model {
                chat.model = model.clone();
            } else if let Ok(model) = std::env::var("INDEXER_CHAT_MODEL") {
                chat.model = model;
            }

            if let Some(ref api_key) = options.chat_api_key {
                chat.api_key = Some(api_key.clone());
            } else if let Ok(api_key) = std::env::var("INDEXER_CHAT_API_KEY") {
                chat.api_key = Some(api_key);
            }
        }

        embeddings_from_cli_or_env
    }
}

/// Options for the init command
#[derive(Debug, Default)]
pub struct InitOptions {
    pub embedding_api_base: Option<String>,
    pub embedding_model: Option<String>,
    pub embedding_api_key: Option<String>,
    pub qdrant_url: Option<String>,
    pub qdrant_collection_prefix: Option<String>,
    pub chat_api_base: Option<String>,
    pub chat_model: Option<String>,
    pub chat_api_key: Option<String>,
}

/// Returns the default config path: ~/.indexer.toml
pub fn home_config_path() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".indexer.toml"))
}

/// Returns the legacy XDG config path: ~/.config/indexer/config.toml
fn dirs_config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|p| p.join("indexer").join("config.toml"))
}

// Re-export dirs for config path detection
mod dirs {
    use std::path::PathBuf;

    pub fn home_dir() -> Option<PathBuf> {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            std::env::var_os("HOME").map(PathBuf::from)
        }
        #[cfg(target_os = "windows")]
        {
            std::env::var_os("USERPROFILE").map(PathBuf::from)
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            None
        }
    }

    pub fn config_dir() -> Option<PathBuf> {
        #[cfg(target_os = "macos")]
        {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))
        }
        #[cfg(target_os = "linux")]
        {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        }
        #[cfg(target_os = "windows")]
        {
            std::env::var_os("APPDATA").map(PathBuf::from)
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            None
        }
    }
}
