//! ctx-ai: AI/RAG plugin for ctx
//!
//! This library provides AI-powered code assistance features:
//! - Ask questions about the codebase using RAG (Retrieval Augmented Generation)
//! - Debug issues by analyzing error messages and stack traces
//! - Analyze logs across multiple services to find root causes
//! - Evaluate RAG quality with RAGAS metrics
//!
//! # Example
//!
//! ```no_run
//! use ctx_ai::commands;
//!
//! # async fn example() -> anyhow::Result<()> {
//! // Ask a question about the codebase
//! let answer = commands::ask_codebase(
//!     "How does authentication work?",
//!     "my-project",
//!     Default::default(),
//! ).await?;
//!
//! println!("Answer: {}", answer.answer);
//! # Ok(())
//! # }
//! ```

pub mod commands;

// Re-export debug types from ctx for convenience
pub use ctx::debug::{DebugAnalysis, DebugEngine, InvestigationStep, LikelyCause};
pub use ctx::eval::{EvalMetrics, EvalResult, EvalSample, EvalSet, RagasEvaluator};
