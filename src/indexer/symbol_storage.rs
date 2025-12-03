//! Symbol storage middleware for persisting extracted symbols to Qdrant
//!
//! This module provides a transformer that extracts symbols from node metadata
//! and stores them in a dedicated symbol collection for code intelligence features.

use crate::config::Config;
use crate::symbols::{Symbol, SymbolStore};
use anyhow::Result;
use std::sync::Arc;
use swiftide::indexing::Node;
use swiftide::traits::{Transformer, WithIndexingDefaults};
use tokio::sync::Mutex;

/// Collector for symbols extracted during pipeline execution.
/// Symbols are accumulated and then persisted in a batch at the end.
#[derive(Clone)]
pub struct SymbolCollector {
    symbols: Arc<Mutex<Vec<Symbol>>>,
    config: Config,
    index_name: String,
}

impl SymbolCollector {
    pub fn new(config: Config, index_name: &str) -> Self {
        Self {
            symbols: Arc::new(Mutex::new(Vec::new())),
            config,
            index_name: index_name.to_string(),
        }
    }

    /// Add symbols to the collector
    pub async fn add_symbols(&self, new_symbols: Vec<Symbol>) {
        let mut symbols = self.symbols.lock().await;
        symbols.extend(new_symbols);
    }

    /// Get the count of collected symbols
    pub async fn count(&self) -> usize {
        self.symbols.lock().await.len()
    }

    /// Persist all collected symbols to the symbol store.
    /// Returns the number of symbols persisted.
    pub async fn persist(&self) -> Result<u64> {
        let symbols = {
            let mut guard = self.symbols.lock().await;
            std::mem::take(&mut *guard)
        };

        if symbols.is_empty() {
            tracing::debug!("No symbols to persist");
            return Ok(0);
        }

        tracing::info!("Persisting {} symbols to symbol store...", symbols.len());

        let store = SymbolStore::new(self.config.clone(), &self.index_name).await?;

        // Generate embeddings for each symbol
        let mut embeddings = Vec::with_capacity(symbols.len());
        for symbol in &symbols {
            let embedding_text = format!(
                "{} {} {} {}",
                symbol.name,
                symbol.kind.as_str(),
                symbol.signature.as_deref().unwrap_or(""),
                symbol.file_path
            );
            let embedding = store.generate_embedding_for_text(&embedding_text).await?;
            embeddings.push(embedding);
        }

        let count = store.upsert_symbols(symbols, embeddings).await?;
        tracing::info!("✅ Persisted {} symbols to symbol store", count);

        Ok(count)
    }
}

/// Transformer that extracts symbols from node metadata and collects them
#[derive(Clone)]
pub struct SymbolStorageTransformer {
    collector: SymbolCollector,
}

impl SymbolStorageTransformer {
    pub fn new(collector: SymbolCollector) -> Self {
        Self { collector }
    }
}

impl WithIndexingDefaults for SymbolStorageTransformer {}

#[async_trait::async_trait]
impl Transformer for SymbolStorageTransformer {
    async fn transform_node(&self, node: Node) -> Result<Node> {
        // Extract symbols from node metadata
        if let Some(symbols_json) = node.metadata.get("extracted_symbols") {
            if let Some(json_str) = symbols_json.as_str() {
                match serde_json::from_str::<Vec<Symbol>>(json_str) {
                    Ok(symbols) => {
                        if !symbols.is_empty() {
                            tracing::trace!(
                                "Collecting {} symbols from {}",
                                symbols.len(),
                                node.path.display()
                            );
                            self.collector.add_symbols(symbols).await;
                        }
                    }
                    Err(e) => {
                        tracing::warn!(
                            "Failed to parse extracted symbols from {}: {}",
                            node.path.display(),
                            e
                        );
                    }
                }
            }
        }

        Ok(node)
    }

    fn concurrency(&self) -> Option<usize> {
        Some(8) // Allow parallel collection
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::symbols::{SymbolKind, SymbolRelations, Visibility};
    use std::path::PathBuf;

    fn create_test_symbol(name: &str, file_path: &str) -> Symbol {
        Symbol {
            name: name.to_string(),
            qualified_name: name.to_string(),
            kind: SymbolKind::Function,
            file_path: file_path.to_string(),
            start_line: 1,
            end_line: 10,
            signature: Some(format!("fn {}()", name)),
            containing_type: None,
            visibility: Visibility::Public,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        }
    }

    #[tokio::test]
    async fn test_symbol_collector_accumulates() {
        let config = Config::default();
        let collector = SymbolCollector::new(config, "test");

        let symbols1 = vec![create_test_symbol("foo", "src/lib.rs")];
        let symbols2 = vec![
            create_test_symbol("bar", "src/main.rs"),
            create_test_symbol("baz", "src/main.rs"),
        ];

        collector.add_symbols(symbols1).await;
        assert_eq!(collector.count().await, 1);

        collector.add_symbols(symbols2).await;
        assert_eq!(collector.count().await, 3);
    }

    #[tokio::test]
    async fn test_transformer_extracts_symbols() {
        let config = Config::default();
        let collector = SymbolCollector::new(config, "test");
        let transformer = SymbolStorageTransformer::new(collector.clone());

        let symbols = vec![create_test_symbol("test_fn", "src/test.rs")];
        let symbols_json = serde_json::to_string(&symbols).unwrap();

        let mut node = Node::new(PathBuf::from("src/test.rs"));
        node.metadata.insert(
            "extracted_symbols".to_string(),
            serde_json::Value::String(symbols_json),
        );

        let _result = transformer.transform_node(node).await.unwrap();

        assert_eq!(collector.count().await, 1);
    }
}
