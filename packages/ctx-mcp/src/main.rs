//! ctx-mcp: Standalone MCP server binary for ctx
//!
//! This binary provides MCP (Model Context Protocol) server functionality
//! as a standalone executable. It exposes core code intelligence tools
//! for LLM integration.
//!
//! # Usage
//!
//! ```bash
//! # Start with stdio transport (default)
//! ctx-mcp
//!
//! # Start with SSE transport
//! ctx-mcp --sse --host 127.0.0.1 --port 8080
//!
//! # Specify index and root path
//! ctx-mcp --index my-project --root /path/to/project
//! ```

use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use ctx::config::Config;
use ctx::mcp::McpServer;

/// MCP server for ctx - core code intelligence tools
#[derive(Parser)]
#[command(name = "ctx-mcp")]
#[command(about = "MCP server for ctx - provides code intelligence tools for LLM integration")]
#[command(version)]
struct Cli {
    /// Path to configuration file
    #[arg(short, long)]
    config: Option<PathBuf>,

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
    #[arg(long, default_value = "8080")]
    port: u16,

    /// Index name to serve (defaults to current directory)
    #[arg(short, long)]
    index: Option<String>,

    /// Root directory for resolving relative file paths (defaults to current directory)
    #[arg(short, long)]
    root: Option<PathBuf>,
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

    // Canonicalize root path if provided, otherwise use current directory
    let root_path = match cli.root {
        Some(p) => Some(p.canonicalize().unwrap_or(p)),
        None => std::env::current_dir().ok(),
    };

    // index is Option<String> - when None, server will search all indexes
    let server = McpServer::new(config.clone(), cli.index, root_path);

    // Determine transport (default to stdio)
    if cli.sse {
        tracing::info!("Starting ctx-mcp with SSE transport on {}:{}", cli.host, cli.port);
        server.serve_sse(&cli.host, cli.port).await?;
    } else {
        // Default to stdio (also when --stdio is explicitly set)
        tracing::info!("Starting ctx-mcp with stdio transport");
        server.serve_stdio().await?;
    }

    Ok(())
}
