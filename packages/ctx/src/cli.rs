use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

// Re-export spec CLI types from ctx-spec
pub use ctx_spec::cli::{SpecArgs, SpecCommand};

/// Pipeline implementation to use for indexing
#[derive(Debug, Clone, Copy, Default, ValueEnum)]
pub enum PipelineType {
    /// Use Swiftide pipeline with streaming architecture (default)
    #[default]
    Swiftide,
    /// Use primitive line-based chunking pipeline
    Primitive,
}

#[derive(Parser)]
#[command(name = "ctx")]
#[command(about = "A codebase indexing tool with MCP server for LLM integration")]
#[command(version)]
pub struct Cli {
    /// Path to configuration file
    #[arg(short, long, global = true)]
    pub config: Option<PathBuf>,

    /// Enable verbose output
    #[arg(short, long, global = true)]
    pub verbose: bool,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
#[command(allow_external_subcommands = true)]
pub enum Commands {
    /// Index a codebase directory
    Index {
        /// Path to the directory to index
        path: PathBuf,

        /// Name for this index (defaults to directory name)
        #[arg(short, long)]
        name: Option<String>,

        /// Force re-index even if already indexed
        #[arg(short, long)]
        force: bool,

        /// Pipeline implementation to use (swiftide: streaming, primitive: line-based)
        #[arg(short, long, value_enum, default_value = "swiftide")]
        pipeline: PipelineType,

        /// Capture PDF page images during indexing (for visual reference)
        #[arg(long)]
        capture_images: bool,

        /// Suppress progress output during indexing
        #[arg(short, long)]
        quiet: bool,

        /// Exclude test files from indexing (default: true per config)
        /// Use --no-exclude-tests to include test files
        #[arg(long, default_value = "true", action = clap::ArgAction::Set)]
        exclude_tests: bool,

        /// Enable symbol extraction during indexing (requires ctx compiled with 'symbols' feature)
        /// Extracts function/class definitions, call relationships, and type hierarchies
        #[arg(long)]
        with_symbols: bool,
    },

    /// Search the indexed codebase
    Search {
        /// Search query
        query: String,

        /// Maximum number of results to return
        #[arg(short, long, default_value = "10")]
        limit: usize,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Use FastEmbed for local embedding generation (opt-in)
        #[arg(long)]
        fastembed: bool,

        /// Use hybrid search combining semantic (dense vectors) + lexical (probe)
        /// Uses RRF (Reciprocal Rank Fusion) to merge results from both search types
        #[arg(long)]
        hybrid: bool,

        /// Disable reranking for this search (overrides config setting)
        #[arg(long)]
        no_rerank: bool,

        /// Filter by content types (code, test, docs, config, generated, data)
        /// Can be specified multiple times: --content-type code --content-type test
        #[arg(long = "content-type", value_name = "TYPE")]
        content_types: Option<Vec<String>>,

        /// Exclude content types from results
        /// Can be specified multiple times: --exclude-type generated --exclude-type data
        #[arg(long = "exclude-type", value_name = "TYPE")]
        exclude_content_types: Option<Vec<String>>,

        /// Filter by programming languages
        /// Can be specified multiple times: --language rust --language python
        #[arg(long = "language", value_name = "LANG")]
        languages: Option<Vec<String>>,

        /// Include files matching glob patterns
        /// Can be specified multiple times: --pattern "src/**/*.rs"
        #[arg(long = "pattern", value_name = "GLOB")]
        file_patterns: Option<Vec<String>>,

        /// Exclude files matching glob patterns
        /// Can be specified multiple times: --exclude "**/test/**"
        #[arg(long = "exclude", value_name = "GLOB")]
        exclude_patterns: Option<Vec<String>>,

        /// Include LLM-generated synthesis with summary, key findings, and suggested searches
        #[arg(long)]
        synthesize: bool,

        /// Use terse output mode for concise synthesis (requires --synthesize)
        #[arg(long)]
        terse: bool,

        /// Group results by file (shows file-level summary with chunk count and line ranges)
        #[arg(long)]
        group_by_file: bool,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Start the MCP server
    Serve {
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
        #[arg(long, default_value = "8080")]
        port: u16,

        /// Index name to serve (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Root directory for resolving relative file paths (defaults to current directory)
        #[arg(short, long)]
        root: Option<PathBuf>,
    },

    /// Watch a directory and incrementally update the index on changes
    Watch {
        /// Path to the directory to watch
        path: PathBuf,

        /// Name for this index (defaults to directory name)
        #[arg(short, long)]
        name: Option<String>,

        /// Force full re-index before watching
        #[arg(short, long)]
        force: bool,

        /// Debounce time in milliseconds (default: 500)
        #[arg(long, default_value = "500")]
        debounce: u64,

        /// Pipeline implementation to use (swiftide: streaming, primitive: line-based)
        #[arg(short = 'P', long, value_enum, default_value = "swiftide")]
        pipeline: PipelineType,

        /// Skip initial sync scan (start watching immediately without checking for missed changes)
        #[arg(long)]
        no_initial_sync: bool,

        /// Exclude test files from indexing (default: true per config)
        /// Use --no-exclude-tests to include test files
        #[arg(long, default_value = "true", action = clap::ArgAction::Set)]
        exclude_tests: bool,

        /// Enable symbol extraction during indexing (requires ctx compiled with 'symbols' feature)
        /// Extracts function/class definitions, call relationships, and type hierarchies
        #[arg(long)]
        with_symbols: bool,
    },

    /// Manage configuration settings
    Config {
        #[command(subcommand)]
        action: Option<ConfigAction>,
    },

    /// Initialize configuration file
    Init {
        /// Embedding API base URL
        #[arg(long)]
        embedding_api_base: Option<String>,

        /// Embedding model name
        #[arg(long)]
        embedding_model: Option<String>,

        /// Embedding API key
        #[arg(long, default_value = "BLANK")]
        embedding_api_key: Option<String>,

        /// Qdrant server URL
        #[arg(long, default_value = "http://localhost:6334")]
        qdrant_url: Option<String>,

        /// Qdrant collection prefix
        #[arg(long, default_value = "ctx")]
        qdrant_collection_prefix: Option<String>,

        /// Chat API base URL
        #[arg(long)]
        chat_api_base: Option<String>,

        /// Chat model name
        #[arg(long)]
        chat_model: Option<String>,

        /// Chat API key
        #[arg(long, default_value = "BLANK")]
        chat_api_key: Option<String>,

        /// Disable interactive prompts (error if required config is missing)
        #[arg(short, long)]
        quiet: bool,

        /// Output path for configuration file (defaults to ~/.ctx.toml)
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// List discovered plugins
    ListPlugins,

    /// OpenSpec functionality for spec-driven development
    Spec {
        #[command(flatten)]
        args: SpecArgs,
    },

    /// External plugin command (ctx-<name>)
    #[command(external_subcommand)]
    External(Vec<String>),
}

#[derive(Subcommand)]
pub enum ConfigAction {
    /// Get a configuration value
    Get {
        /// Configuration key (dot notation, e.g., embedding.model)
        key: String,
    },

    /// Set a configuration value
    Set {
        /// Configuration key (dot notation, e.g., embedding.model)
        key: String,

        /// Value to set
        value: String,
    },
}
