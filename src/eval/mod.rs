//! Evaluation framework for RAG quality benchmarking
//!
//! This module provides RAGAS-style evaluation metrics for assessing
//! the quality of retrieval and answer generation.

mod ragas;

pub use ragas::{EvalMetrics, EvalResult, EvalSet, EvalSample, RagasEvaluator};

