//! Indexer - A codebase indexing tool with MCP server for LLM integration
//!
//! This library provides functionality for:
//! - Indexing codebases with semantic embeddings
//! - Searching indexed code using natural language
//! - Exposing search via Model Context Protocol (MCP)
//!
//! # Example
//!
//! ```no_run
//! use indexer::config::Config;
//! use indexer::indexer::IndexingPipeline;
//!
//! # async fn example() -> anyhow::Result<()> {
//! let config = Config::default();
//! let pipeline = IndexingPipeline::new(config);
//!
//! let summary = pipeline.index(
//!     std::path::Path::new("./my-project"),
//!     "my-project",
//!     false,
//! ).await?;
//!
//! println!("Indexed {} files", summary.files_processed);
//! # Ok(())
//! # }
//! ```

pub mod cli;
pub mod config;
pub mod debug;
pub mod docgen;
pub mod docs;
pub mod eval;
pub mod git;
pub mod indexer;
pub mod logs;
pub mod mcp;
pub mod search;
pub mod symbols;
pub mod web;

