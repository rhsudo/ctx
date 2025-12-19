use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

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

    /// Ask a question about the codebase and get an AI-generated answer
    Ask {
        /// The question to ask about the codebase
        question: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum number of code chunks to retrieve for context
        #[arg(short, long, default_value = "10")]
        limit: usize,

        /// Enable HyDE (Hypothetical Document Embeddings) for better retrieval
        #[arg(long)]
        hyde: bool,

        /// Enable sub-question generation for complex queries
        #[arg(long)]
        expand: bool,

        /// Skip LLM reasoning and return raw search results
        #[arg(long)]
        no_reasoning: bool,

        /// Disable reranking for this query (overrides config setting)
        #[arg(long)]
        no_rerank: bool,

        /// Output as JSON
        #[arg(long)]
        json: bool,

        /// Use FastEmbed for local embedding generation (opt-in)
        #[arg(long)]
        fastembed: bool,

        /// Session ID for maintaining context across multiple questions
        #[arg(long)]
        session: Option<String>,

        /// Use terse output mode for concise responses
        #[arg(long)]
        terse: bool,
    },

    /// Debug an issue by analyzing error messages or symptoms
    Debug {
        /// Description of the issue or symptom (e.g., "users getting 401 after login")
        #[arg(required_unless_present_any = ["file", "stdin"])]
        description: Option<String>,

        /// Read error/stack trace from a file
        #[arg(short, long)]
        file: Option<PathBuf>,

        /// Read error/stack trace from stdin (e.g., `cargo build 2>&1 | ctx debug --stdin`)
        #[arg(long)]
        stdin: bool,

        /// Index name to analyze (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Output as JSON
        #[arg(long)]
        json: bool,

        /// Use FastEmbed for local embedding generation (opt-in)
        #[arg(long)]
        fastembed: bool,

        /// Session ID for maintaining context across debug sessions
        #[arg(long)]
        session: Option<String>,
    },

    /// Evaluate RAG quality using RAGAS metrics
    Eval {
        /// Path to evaluation set JSON file
        #[arg(short, long)]
        eval_set: Option<PathBuf>,

        /// Index name to evaluate against (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Record a new ground truth sample
        #[arg(long)]
        record: bool,

        /// Question to record (with --record)
        #[arg(long)]
        question: Option<String>,

        /// Ground truth answer (with --record)
        #[arg(long)]
        ground_truth: Option<String>,

        /// Output results as JSON
        #[arg(long)]
        json: bool,

        /// Export results in RAGAS-compatible format
        #[arg(long)]
        export: Option<PathBuf>,

        /// Use FastEmbed for local embedding generation
        #[arg(long)]
        fastembed: bool,
    },

    /// Analyze logs to identify root causes across services
    Analyze {
        /// Path to log file or directory of log files
        #[arg(required_unless_present = "stdin")]
        path: Option<PathBuf>,

        /// Read log content from stdin (e.g., `cat logs.txt | ctx analyze --stdin`)
        #[arg(long)]
        stdin: bool,

        /// Comma-separated list of index names to search (e.g., "service-a,service-b")
        #[arg(short, long, value_delimiter = ',')]
        indexes: Option<Vec<String>>,

        /// Auto-discover and search all available indexes
        #[arg(long)]
        all_indexes: bool,

        /// Perform analysis without indexing logs to Qdrant (faster for one-off analysis)
        #[arg(long)]
        ephemeral: bool,

        /// Maximum number of code search results per collection
        #[arg(short, long, default_value = "10")]
        limit: usize,

        /// Output as JSON
        #[arg(long)]
        json: bool,

        /// Use FastEmbed for local embedding generation (opt-in)
        #[arg(long)]
        fastembed: bool,
    },

    /// Search the web and synthesize an answer
    WebSearch {
        /// The search query
        query: String,

        /// Include local code index in the search
        #[arg(short, long)]
        index: Option<String>,

        /// Output results to a file
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// Session ID for maintaining context across multiple web searches
        #[arg(long)]
        session: Option<String>,

        /// Use terse output mode for concise responses
        #[arg(long)]
        terse: bool,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Conduct comprehensive research on a topic
    Research {
        /// The research topic
        topic: String,

        /// Include local code index in the research
        #[arg(short, long)]
        index: Option<String>,

        /// Output research report to a file
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// Keep the web collection after research completes
        #[arg(long)]
        persist: bool,

        /// Maximum number of search queries
        #[arg(long)]
        max_queries: Option<usize>,

        /// Maximum number of research iterations
        #[arg(long)]
        max_iterations: Option<usize>,

        /// Session ID for maintaining context across multiple research sessions
        #[arg(long)]
        session: Option<String>,

        /// Use terse output mode for concise responses
        #[arg(long)]
        terse: bool,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Index and search external documentation
    Docs {
        #[command(subcommand)]
        action: DocsAction,
    },

    /// Generate documentation from indexed codebase using AI
    Docgen {
        /// Output directory for generated documentation (default: ./docs)
        #[arg(short, long, default_value = "./docs")]
        output: std::path::PathBuf,

        /// Index name to generate documentation from (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Comma-separated list of sections to generate (e.g., "overview,api")
        /// If not specified, generates all standard sections
        #[arg(short, long, value_delimiter = ',')]
        sections: Option<Vec<String>>,

        /// Show documentation plan without generating files
        #[arg(long)]
        dry_run: bool,

        /// Regenerate all sections even if they already exist
        #[arg(short, long)]
        force: bool,

        /// Enable verbose output showing agent reasoning
        #[arg(short, long)]
        verbose: bool,

        /// Skip git review workflow and apply changes directly
        /// By default, docgen creates a preview branch and prompts for approval
        #[arg(long)]
        autoaccept: bool,
    },

    /// Search for symbols (functions, classes, structs, etc.) in the indexed codebase
    Symbols {
        /// Symbol name to search for
        name: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Filter by symbol kind (function, method, class, struct, trait, interface, type, constant, variable, module)
        #[arg(short, long)]
        kind: Option<String>,

        /// Filter to search within specific file
        #[arg(short, long)]
        file: Option<String>,

        /// Only show definitions (not references)
        #[arg(long)]
        definitions_only: bool,

        /// Only show references (not definitions)
        #[arg(long)]
        references_only: bool,

        /// Maximum number of results to return
        #[arg(short, long, default_value = "20")]
        limit: usize,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Find functions/methods that call a symbol (callers)
    Callers {
        /// Symbol name to find callers of
        name: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum depth of call chain to traverse (default: 1)
        #[arg(short, long, default_value = "1")]
        depth: u32,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Find functions/methods called by a symbol (callees)
    Callees {
        /// Symbol name to find callees of
        name: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum depth of call chain to traverse (default: 1)
        #[arg(short, long, default_value = "1")]
        depth: u32,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Find all references to a symbol (where it's used)
    References {
        /// Symbol name to find references of
        name: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum number of results to return
        #[arg(short, long, default_value = "50")]
        limit: usize,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Find the definition of a symbol
    Definition {
        /// Symbol name to find definition of
        name: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Find implementations of a trait or interface
    Implementations {
        /// Trait or interface name to find implementations of
        name: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum number of results to return
        #[arg(short, long, default_value = "50")]
        limit: usize,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Analyze the impact of changes to a symbol
    ImpactAnalysis {
        /// Symbol name to analyze impact for
        name: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum depth of call chain to analyze (default: 3)
        #[arg(short, long, default_value = "3")]
        depth: u32,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Analyze git diff and find affected code in the index
    DiffAnalyze {
        /// Git range to analyze (e.g., HEAD~5..HEAD, main..feature)
        range: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Only show changed files without code impact analysis
        #[arg(long)]
        files_only: bool,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Search git blame for commits matching a query
    BlameSearch {
        /// Search query (matches commit message, author, or SHA)
        query: String,

        /// Files to search (defaults to all tracked files, or use glob pattern)
        #[arg(short, long)]
        files: Option<Vec<String>>,

        /// Index name to correlate with code (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum number of results to return
        #[arg(short, long, default_value = "20")]
        limit: usize,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Analyze the impact of changes to a file on the codebase
    ChangeImpact {
        /// File path to analyze (relative to repository root)
        file: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Include transitive callers in analysis
        #[arg(long)]
        transitive: bool,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Find type implementations (e.g., "impl From<X> for Y", "impl Trait for Type")
    Types {
        /// Type pattern to search for (e.g., "impl From", "impl Iterator")
        pattern: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum number of results to return
        #[arg(short, long, default_value = "50")]
        limit: usize,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Navigate type hierarchy (supertypes, subtypes)
    Hierarchy {
        /// Type name to analyze
        name: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Show subtypes (implementations, subclasses)
        #[arg(long)]
        subtypes: bool,

        /// Show supertypes (traits, base classes)
        #[arg(long)]
        supertypes: bool,

        /// Maximum depth to traverse (default: 3)
        #[arg(short, long, default_value = "3")]
        depth: u32,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Find generic type instantiations
    Generics {
        /// Generic type to find instantiations for (e.g., "Vec", "HashMap", "Option")
        name: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum number of results to return
        #[arg(short, long, default_value = "50")]
        limit: usize,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Manage debugging sessions for maintaining context across queries
    Session {
        #[command(subcommand)]
        action: SessionAction,
    },
}

#[derive(Subcommand)]
pub enum SessionAction {
    /// List all active sessions
    List {
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Show details of a specific session
    Show {
        /// Session ID to show
        id: String,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Clear a session's context
    Clear {
        /// Session ID to clear
        id: String,
    },

    /// Create a new session with a problem statement
    Create {
        /// Problem or question being investigated
        problem: String,

        /// Optional custom session ID (auto-generated if not provided)
        #[arg(short, long)]
        id: Option<String>,

        /// Initial hypothesis about the root cause
        #[arg(long)]
        hypothesis: Option<String>,
    },

    /// Add an insight or finding to a session
    Insight {
        /// Session ID
        id: String,

        /// Insight to add
        insight: String,
    },
}

#[derive(Subcommand)]
pub enum DocsAction {
    /// Index documentation from a local path or URL
    Index {
        /// Local directory path or documentation URL to index
        source: String,

        /// Name for this documentation collection
        #[arg(short, long)]
        name: Option<String>,

        /// Force re-index even if already indexed
        #[arg(short, long)]
        force: bool,

        /// Maximum pages to crawl (URL mode only)
        #[arg(long)]
        max_pages: Option<usize>,

        /// Generate summary and save to file after indexing
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Search indexed documentation
    Search {
        /// Search query
        query: String,

        /// Maximum number of results to return
        #[arg(short, long, default_value = "10")]
        limit: usize,

        /// Documentation collection to search (searches all if not specified)
        #[arg(short, long)]
        collection: Option<String>,

        /// Disable reranking for this search (overrides config setting)
        #[arg(long)]
        no_rerank: bool,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// List indexed documentation collections
    List {
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Generate a summary of indexed documentation
    Summarize {
        /// Documentation collection to summarize
        collection: String,

        /// Output summary to a file
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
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
