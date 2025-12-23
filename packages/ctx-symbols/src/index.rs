//! Symbol index operations for querying and managing symbol data

use super::{Symbol, SymbolKind, SymbolSearchResult};
use anyhow::Result;
use ctx_core::config::Config;

/// Query parameters for symbol search
#[derive(Debug, Clone, Default)]
pub struct SymbolQuery {
    /// Symbol name to search for (supports partial matching)
    pub name: Option<String>,

    /// Filter by symbol kind
    pub kind: Option<SymbolKind>,

    /// Filter by file path
    pub file_path: Option<String>,

    /// Only return definitions (not references)
    pub definitions_only: bool,

    /// Only return references (not definitions)
    pub references_only: bool,

    /// Maximum results to return
    pub limit: usize,
}

impl SymbolQuery {
    pub fn new() -> Self {
        Self {
            limit: 50,
            ..Default::default()
        }
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn kind(mut self, kind: SymbolKind) -> Self {
        self.kind = Some(kind);
        self
    }

    pub fn file(mut self, path: impl Into<String>) -> Self {
        self.file_path = Some(path.into());
        self
    }

    pub fn definitions_only(mut self) -> Self {
        self.definitions_only = true;
        self.references_only = false;
        self
    }

    pub fn references_only(mut self) -> Self {
        self.references_only = true;
        self.definitions_only = false;
        self
    }

    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }
}

/// High-level symbol index providing search and navigation capabilities
pub struct SymbolIndex {
    store: super::SymbolStore,
    #[allow(dead_code)]
    config: Config,
}

impl SymbolIndex {
    /// Create a new symbol index
    pub async fn new(config: Config, index_name: &str) -> Result<Self> {
        let store = super::SymbolStore::new(config.clone(), index_name).await?;
        Ok(Self { store, config })
    }

    /// Search for symbols matching the query
    pub async fn search(&self, query: &SymbolQuery) -> Result<Vec<SymbolSearchResult>> {
        let name = query.name.as_deref().unwrap_or("");

        if name.is_empty() && query.file_path.is_none() && query.kind.is_none() {
            anyhow::bail!("At least one of name, kind, or file must be specified");
        }

        // Use semantic search for name-based queries, filter search otherwise
        if !name.is_empty() {
            self.store
                .find_by_name(name, query.kind, query.file_path.as_deref(), query.limit)
                .await
        } else if let Some(ref file_path) = query.file_path {
            let symbols = self.store.find_by_file(file_path, query.kind).await?;
            Ok(symbols
                .into_iter()
                .take(query.limit)
                .map(|s| SymbolSearchResult {
                    symbol: s,
                    score: 1.0,
                    context: None,
                })
                .collect())
        } else {
            self.store
                .find_by_kind(query.kind.unwrap(), query.limit)
                .await
        }
    }

    /// Find the definition of a symbol by name
    pub async fn find_definition(&self, name: &str) -> Result<Option<Symbol>> {
        self.store.find_definition(name).await
    }

    /// Find all references to a symbol
    pub async fn find_references(
        &self,
        name: &str,
        limit: usize,
    ) -> Result<Vec<SymbolSearchResult>> {
        self.store.find_references(name, limit).await
    }

    /// Get symbols in a specific file
    pub async fn symbols_in_file(&self, file_path: &str) -> Result<Vec<Symbol>> {
        self.store.find_by_file(file_path, None).await
    }

    /// Check if the symbol index exists for the given index
    pub async fn exists(&self) -> Result<bool> {
        self.store.collection_exists().await
    }

    /// Get statistics about the symbol index
    pub async fn stats(&self) -> Result<SymbolIndexStats> {
        self.store.get_stats().await
    }
}

/// Statistics about a symbol index
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct SymbolIndexStats {
    pub total_symbols: u64,
    pub functions: u64,
    pub methods: u64,
    pub classes: u64,
    pub structs: u64,
    pub traits: u64,
    pub other: u64,
}
