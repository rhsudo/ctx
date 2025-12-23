//! ctx-core: Core library for ctx
//!
//! This library contains shared configuration, storage abstractions, and types
//! used across all ctx packages and plugins.
//!
//! # Modules
//!
//! - `config`: Configuration management and TOML parsing
//! - `types`: Shared type definitions
//! - `storage`: Storage abstraction layer
//! - `plugin`: Plugin discovery and metadata
//! - `observability`: Tracing, metrics, and logging infrastructure (requires `observability` feature)
//! - `testing`: Quality testing framework and fixtures (requires `testing` feature)

pub mod config;
pub mod observability;
pub mod plugin;
pub mod storage;
#[cfg(feature = "testing")]
pub mod testing;
pub mod types;
