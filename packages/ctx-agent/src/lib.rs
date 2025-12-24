//! ctx-agent: AI agent for autonomous code modifications
//!
//! This library provides an AI agent that can modify code files
//! using MCP tools and OpenAI-compatible function calling.
//!
//! # Features
//!
//! - Process `@ai` comments in source files
//! - Execute instructions using OpenAI function calling
//! - Validate changes with configurable commands (cargo check, cargo fmt)
//! - Watch directories for changes
//!
//! # Example
//!
//! ```no_run
//! use ctx_agent::{Agent, AgentConfig, OpenAIBackend};
//!
//! # async fn example() -> anyhow::Result<()> {
//! let config = AgentConfig::default();
//! let backend = OpenAIBackend::new(&config)?;
//! let agent = Agent::new(backend, config);
//!
//! // Run agent on a file with an instruction
//! agent.run_on_file("src/main.rs", "refactor to use async/await").await?;
//! # Ok(())
//! # }
//! ```

pub mod agent;
pub mod backend;
pub mod comments;
pub mod config;
pub mod executor;
pub mod processing;
pub mod todos;
pub mod tools;
pub mod validator;
pub mod watcher;

// Re-export main types
pub use agent::Agent;
pub use backend::{AgentBackend, OpenAIBackend};
pub use comments::{AiComment, CommentParser};
pub use config::AgentConfig;
pub use executor::ToolExecutor;
pub use processing::{
    ProcessingConfig, ProcessingPhase, ProcessingState, ProcessingTask, ProcessingTracker,
    ReasoningCategory, ReasoningEntry, TaskStatus,
};
pub use todos::{Todo, TodoStatus, TodoStorage};
pub use tools::ToolConverter;
pub use validator::{ValidationResult, Validator};
pub use watcher::{AgentWatcher, AgentWatchEvent};
