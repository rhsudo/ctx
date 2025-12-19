//! Storage abstraction layer for ctx
//!
//! This module provides storage abstractions that can be implemented
//! by different storage backends.

use anyhow::Result;
use async_trait::async_trait;
use serde_json::Value;

/// Trait for vector storage backends
#[async_trait]
pub trait VectorStore: Send + Sync {
    /// Store a vector with associated metadata
    async fn store(
        &self,
        collection: &str,
        id: &str,
        vector: &[f32],
        metadata: Value,
    ) -> Result<()>;

    /// Search for similar vectors
    async fn search(
        &self,
        collection: &str,
        query_vector: &[f32],
        limit: usize,
    ) -> Result<Vec<SearchResult>>;

    /// Delete a collection
    async fn delete_collection(&self, collection: &str) -> Result<()>;
}

/// Search result from vector store
#[derive(Debug, Clone)]
pub struct SearchResult {
    pub id: String,
    pub score: f32,
    pub metadata: Value,
}
