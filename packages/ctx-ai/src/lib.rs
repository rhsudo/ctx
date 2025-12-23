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

pub mod debug;
pub mod eval;
pub mod logs;

pub mod commands;

// Re-export debug types
pub use debug::{
    DebugAnalysis, DebugEngine, ErrorParser, ErrorType, InvestigationStep, LikelyCause, ParsedError,
};

// Re-export eval types
pub use eval::{EvalMetrics, EvalResult, EvalSample, EvalSet, RagasEvaluator};

// Re-export logs types
pub use logs::{
    Correlation, LogAnalysis, LogAnalysisEngine, LogEntry, LogLevel, LogParser, LogReference,
    TimelineEvent,
};
