//! ctx - A codebase indexing tool with MCP server for LLM integration
//!
//! This library provides functionality for:
//! - Indexing codebases with semantic embeddings
//! - Searching indexed code using natural language
//! - Exposing search via Model Context Protocol (MCP)
//!
//! # Example
//!
//! ```no_run
//! use ctx_core::config::Config;
//! use ctx::indexer::IndexingPipeline;
//!
//! # async fn example() -> anyhow::Result<()> {
//! let config = Config::default();
//! let pipeline = IndexingPipeline::new(config);
//!
//! let summary = pipeline.index(
//!     std::path::Path::new("./my-project"),
//!     "my-project",
//!     false, // force
//!     false, // quiet
//! ).await?;
//!
//! println!("Indexed {} files", summary.files_processed);
//! # Ok(())
//! # }
//! ```

pub mod cli;
pub mod indexer;
pub mod mcp;

// Re-export ctx-spec for spec functionality
pub use ctx_spec as spec;

// Re-export core types from ctx-core for convenience
pub use ctx_core::config;
pub use ctx_core::types;

// Re-export search from ctx-search for convenience
pub use ctx_search as search;
