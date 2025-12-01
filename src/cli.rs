use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "indexer")]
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
    },

    /// Start the MCP server
    Serve {
        /// Use stdio transport (default)
        #[arg(long, group = "transport")]
        stdio: bool,

        /// Use SSE transport
        #[arg(long, group = "transport")]
        sse: bool,

        /// Port for SSE server
        #[arg(long, default_value = "8080")]
        port: u16,

        /// Index name to serve (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,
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
    },

    /// Manage configuration settings
    Config {
        #[command(subcommand)]
        action: Option<ConfigAction>,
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

