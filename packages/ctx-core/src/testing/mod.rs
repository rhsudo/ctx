//! Testing infrastructure for ctx
//!
//! This module provides testing utilities, fixtures, and assertion frameworks
//! for quality testing, benchmarking, and integration testing.
//!
//! # Modules
//!
//! - `quality`: Quality testing framework with YAML test definitions
//! - `fixtures`: Test fixtures and sample data generators
//! - `assertions`: Custom assertion types for search quality validation
//!
//! # Usage
//!
//! ```rust,ignore
//! use ctx_core::testing::{QualityTest, QualityTestRunner, Assertion};
//!
//! // Load and run quality tests
//! let tests = QualityTest::from_yaml("tests/quality/search_tests.yaml")?;
//! let runner = QualityTestRunner::new(search_engine);
//! let results = runner.run_all(&tests).await?;
//! ```

pub mod assertions;
pub mod fixtures;
pub mod quality;

pub use assertions::{Assertion, AssertionResult};
pub use fixtures::{TestFixture, TestFixtureBuilder};
pub use quality::{QualityTest, QualityTestResult, QualityTestRunner, TestSuite};
