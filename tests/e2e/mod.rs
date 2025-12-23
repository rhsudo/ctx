//! End-to-End Workflow Tests
//!
//! These tests validate complete user workflows from start to finish,
//! simulating real-world usage patterns like VSCode extension integration.
//!
//! # Test Categories
//!
//! - **Workflow Tests**: Complete user journeys (index → search → synthesize)
//! - **Integration Tests**: Cross-component interaction testing
//! - **Recovery Tests**: Error handling and graceful degradation
//!
//! # Running Tests
//!
//! These tests require external services (Qdrant, OpenAI endpoint).
//! Run with: `cargo test --test e2e -- --ignored`

mod helpers;
mod workflow_tests;

pub use helpers::*;
