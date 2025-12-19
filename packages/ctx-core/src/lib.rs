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

pub mod config;
pub mod plugin;
pub mod storage;
pub mod types;
