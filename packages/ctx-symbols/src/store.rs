//! Symbol storage using Qdrant for persistence and semantic search

use super::index::SymbolIndexStats;
use super::{
    AffectedSymbol, GenericInstantiation, ImpactAnalysisResult, ImpactType, Symbol, SymbolKind,
    SymbolRelations, SymbolSearchResult, TypeHierarchyDirection, TypeHierarchyNode, Visibility,
};
use anyhow::{Context, Result};
use ctx_core::config::{Config, EmbeddingProvider};
use qdrant_client::qdrant::{
    Condition, CreateCollectionBuilder, Distance, Filter, PointStruct, ScrollPointsBuilder,
    SearchPointsBuilder, UpsertPointsBuilder, Value as QdrantValue, VectorParamsBuilder,
};
use qdrant_client::Qdrant;
use std::collections::HashMap;
use uuid::Uuid;

/// Error context for when symbol collection is not found
const SYMBOL_COLLECTION_NOT_FOUND_HINT: &str = "Symbol collection not found. This may indicate:\n\
     • The codebase was indexed before symbol extraction was enabled\n\
     • Symbol extraction is disabled in configuration\n\n\
     To enable symbol features, ensure [symbols].enabled = true in config and re-index:\n\
       ctx index <path> --force";

/// Qdrant-backed symbol storage
pub struct SymbolStore {
    client: Qdrant,
    config: Config,
    collection_name: String,
    index_name: String,
}

impl SymbolStore {
    /// Create a new symbol store for the given index
    pub async fn new(config: Config, index_name: &str) -> Result<Self> {
        let client = Qdrant::from_url(&config.qdrant.url)
            .build()
            .context("Failed to connect to Qdrant")?;

        let collection_name = format!("{}_symbols_{}", config.qdrant.collection_prefix, index_name);

        Ok(Self {
            client,
            config,
            collection_name,
            index_name: index_name.to_string(),
        })
    }

    /// Get the collection name
    pub fn collection_name(&self) -> &str {
        &self.collection_name
    }

    /// Check if the symbol collection exists
    pub async fn collection_exists(&self) -> Result<bool> {
        let collections = self.client.list_collections().await?;
        Ok(collections
            .collections
            .iter()
            .any(|c| c.name == self.collection_name))
    }

    /// Check if symbol collection exists and provide helpful error if not
    /// Use `require = true` for operations that need symbols to exist
    /// Use `require = false` for operations that can gracefully return empty results
    pub async fn ensure_collection_or_hint(&self, require: bool) -> Result<bool> {
        let exists = self.collection_exists().await?;
        if !exists && require {
            anyhow::bail!(
                "Symbol collection '{}' not found for index '{}'.\n\n{}",
                self.collection_name,
                self.index_name,
                SYMBOL_COLLECTION_NOT_FOUND_HINT
            );
        }
        Ok(exists)
    }

    /// Create the symbol collection with appropriate schema
    pub async fn create_collection(&self) -> Result<()> {
        if self.collection_exists().await? {
            tracing::debug!("Symbol collection {} already exists", self.collection_name);
            return Ok(());
        }

        let vector_size = self.config.embedding.vector_size;

        self.client
            .create_collection(
                CreateCollectionBuilder::new(&self.collection_name)
                    .vectors_config(VectorParamsBuilder::new(vector_size, Distance::Cosine)),
            )
            .await
            .context("Failed to create symbol collection")?;

        tracing::info!(
            "Created symbol collection: {} (vector_size: {})",
            self.collection_name,
            vector_size
        );

        Ok(())
    }

    /// Delete the symbol collection
    pub async fn delete_collection(&self) -> Result<()> {
        if !self.collection_exists().await? {
            return Ok(());
        }

        self.client
            .delete_collection(&self.collection_name)
            .await
            .context("Failed to delete symbol collection")?;

        tracing::info!("Deleted symbol collection: {}", self.collection_name);
        Ok(())
    }

    /// Build reverse call index (called_by) for all symbols
    /// This should be called after indexing is complete to populate the called_by relations
    pub async fn build_reverse_call_index(&self) -> Result<u64> {
        if !self.collection_exists().await? {
            return Ok(0);
        }

        tracing::info!(
            "Building reverse call index for symbol collection: {}",
            self.collection_name
        );

        // Get all symbols
        let results = self
            .client
            .scroll(
                ScrollPointsBuilder::new(&self.collection_name)
                    .with_payload(true)
                    .limit(10000),
            )
            .await?;

        let all_symbols: Vec<Symbol> = results
            .result
            .into_iter()
            .filter_map(|p| self.payload_to_symbol(&p.payload))
            .collect();

        tracing::info!(
            "Processing {} symbols for reverse call index",
            all_symbols.len()
        );

        // Build callee -> callers map
        let mut callee_to_callers: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();

        for symbol in &all_symbols {
            for callee in &symbol.relations.calls {
                callee_to_callers
                    .entry(callee.clone())
                    .or_default()
                    .push(symbol.qualified_name.clone());
            }
        }

        // Update symbols with called_by information
        let mut updated_count = 0u64;
        let total_symbols = all_symbols.len();
        for (idx, mut symbol) in all_symbols.into_iter().enumerate() {
            let symbol_name = symbol.name.clone();
            let qualified_name = symbol.qualified_name.clone();

            // Check both simple name and qualified name
            let mut callers = Vec::new();
            if let Some(c) = callee_to_callers.get(&symbol_name) {
                callers.extend(c.clone());
            }
            if let Some(c) = callee_to_callers.get(&qualified_name) {
                callers.extend(c.clone());
            }

            callers.sort();
            callers.dedup();

            if !callers.is_empty() && callers != symbol.relations.called_by {
                symbol.relations.called_by = callers;

                // Generate a new embedding for the updated symbol
                let embedding_text = format!(
                    "{} {} {} {}",
                    symbol.name,
                    symbol.kind.as_str(),
                    symbol.signature.as_deref().unwrap_or(""),
                    symbol.file_path
                );
                let embedding = self.generate_embedding(&embedding_text).await?;

                // Upsert the updated symbol
                self.upsert_symbols(vec![symbol], vec![embedding]).await?;
                updated_count += 1;
            }

            // Progress logging every 100 symbols
            if (idx + 1) % 100 == 0 {
                tracing::debug!(
                    "Reverse index progress: {}/{} symbols processed",
                    idx + 1,
                    total_symbols
                );
            }
        }

        tracing::info!(
            "Built reverse call index: {} symbols updated",
            updated_count
        );
        Ok(updated_count)
    }

    /// Insert or update symbols in batch
    pub async fn upsert_symbols(
        &self,
        symbols: Vec<Symbol>,
        embeddings: Vec<Vec<f32>>,
    ) -> Result<u64> {
        if symbols.is_empty() {
            return Ok(0);
        }

        if symbols.len() != embeddings.len() {
            anyhow::bail!(
                "Symbol count ({}) doesn't match embedding count ({})",
                symbols.len(),
                embeddings.len()
            );
        }

        // Ensure collection exists
        self.create_collection().await?;

        let points: Vec<PointStruct> = symbols
            .iter()
            .zip(embeddings.iter())
            .map(|(symbol, embedding)| {
                let id = Uuid::new_v4().to_string();
                let payload = self.symbol_to_payload(symbol);
                PointStruct::new(id, embedding.clone(), payload)
            })
            .collect();

        let count = points.len() as u64;

        self.client
            .upsert_points(UpsertPointsBuilder::new(&self.collection_name, points))
            .await
            .context("Failed to upsert symbols")?;

        tracing::debug!("Upserted {} symbols to {}", count, self.collection_name);
        Ok(count)
    }

    /// Find symbols by name using semantic search
    pub async fn find_by_name(
        &self,
        name: &str,
        kind: Option<SymbolKind>,
        file_path: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SymbolSearchResult>> {
        if !self.collection_exists().await? {
            return Ok(vec![]);
        }

        // Generate embedding for the name query
        let embedding = self.generate_embedding(name).await?;

        // Build filter conditions
        let mut conditions = vec![];

        if let Some(k) = kind {
            conditions.push(Condition::matches("kind", k.as_str().to_string()));
        }

        if let Some(path) = file_path {
            conditions.push(Condition::matches("file_path", path.to_string()));
        }

        let filter = if conditions.is_empty() {
            None
        } else {
            Some(Filter::must(conditions))
        };

        let mut search_builder =
            SearchPointsBuilder::new(&self.collection_name, embedding, limit as u64)
                .with_payload(true);

        if let Some(f) = filter {
            search_builder = search_builder.filter(f);
        }

        let results = self.client.search_points(search_builder).await?;

        let mut symbol_results = vec![];
        for point in results.result {
            if let Some(symbol) = self.payload_to_symbol(&point.payload) {
                // Additional name matching filter for exact/prefix matches
                if symbol.name.to_lowercase().contains(&name.to_lowercase())
                    || symbol
                        .qualified_name
                        .to_lowercase()
                        .contains(&name.to_lowercase())
                {
                    symbol_results.push(SymbolSearchResult {
                        symbol,
                        score: point.score,
                        context: None,
                    });
                }
            }
        }

        Ok(symbol_results)
    }

    /// Find symbols in a specific file
    pub async fn find_by_file(
        &self,
        file_path: &str,
        kind: Option<SymbolKind>,
    ) -> Result<Vec<Symbol>> {
        if !self.collection_exists().await? {
            return Ok(vec![]);
        }

        let mut conditions = vec![Condition::matches("file_path", file_path.to_string())];

        if let Some(k) = kind {
            conditions.push(Condition::matches("kind", k.as_str().to_string()));
        }

        let filter = Filter::must(conditions);

        let results = self
            .client
            .scroll(
                ScrollPointsBuilder::new(&self.collection_name)
                    .filter(filter)
                    .with_payload(true)
                    .limit(1000),
            )
            .await?;

        let symbols: Vec<Symbol> = results
            .result
            .into_iter()
            .filter_map(|p| self.payload_to_symbol(&p.payload))
            .collect();

        Ok(symbols)
    }

    /// Find symbols by kind
    pub async fn find_by_kind(
        &self,
        kind: SymbolKind,
        limit: usize,
    ) -> Result<Vec<SymbolSearchResult>> {
        if !self.collection_exists().await? {
            return Ok(vec![]);
        }

        let filter = Filter::must([Condition::matches("kind", kind.as_str().to_string())]);

        let results = self
            .client
            .scroll(
                ScrollPointsBuilder::new(&self.collection_name)
                    .filter(filter)
                    .with_payload(true)
                    .limit(limit as u32),
            )
            .await?;

        let symbols: Vec<SymbolSearchResult> = results
            .result
            .into_iter()
            .filter_map(|p| {
                self.payload_to_symbol(&p.payload)
                    .map(|s| SymbolSearchResult {
                        symbol: s,
                        score: 1.0,
                        context: None,
                    })
            })
            .collect();

        Ok(symbols)
    }

    /// Find the definition of a symbol (exact match)
    pub async fn find_definition(&self, name: &str) -> Result<Option<Symbol>> {
        if !self.collection_exists().await? {
            return Ok(None);
        }

        // Try exact name match first
        let filter = Filter::should([
            Condition::matches("name", name.to_string()),
            Condition::matches("qualified_name", name.to_string()),
        ]);

        let results = self
            .client
            .scroll(
                ScrollPointsBuilder::new(&self.collection_name)
                    .filter(filter)
                    .with_payload(true)
                    .limit(1),
            )
            .await?;

        Ok(results
            .result
            .into_iter()
            .next()
            .and_then(|p| self.payload_to_symbol(&p.payload)))
    }

    /// Find references to a symbol (chunks that use it)
    pub async fn find_references(
        &self,
        name: &str,
        limit: usize,
    ) -> Result<Vec<SymbolSearchResult>> {
        // For Phase 1, we use semantic search to find related symbols
        // In Phase 2+, we'll use the called_by relation
        self.find_by_name(name, None, None, limit).await
    }

    /// Get statistics about the symbol index
    pub async fn get_stats(&self) -> Result<SymbolIndexStats> {
        if !self.collection_exists().await? {
            return Ok(SymbolIndexStats::default());
        }

        let info = self.client.collection_info(&self.collection_name).await?;
        let total = info.result.and_then(|r| r.points_count).unwrap_or(0);

        // Count by kind
        let mut stats = SymbolIndexStats {
            total_symbols: total,
            ..Default::default()
        };

        // Query counts for each kind
        for kind in [
            SymbolKind::Function,
            SymbolKind::Method,
            SymbolKind::Class,
            SymbolKind::Struct,
            SymbolKind::Trait,
        ] {
            let filter = Filter::must([Condition::matches("kind", kind.as_str().to_string())]);

            if let Ok(count_result) = self
                .client
                .count(
                    qdrant_client::qdrant::CountPointsBuilder::new(&self.collection_name)
                        .filter(filter),
                )
                .await
            {
                let count = count_result.result.map(|r| r.count).unwrap_or(0);
                match kind {
                    SymbolKind::Function => stats.functions = count,
                    SymbolKind::Method => stats.methods = count,
                    SymbolKind::Class => stats.classes = count,
                    SymbolKind::Struct => stats.structs = count,
                    SymbolKind::Trait => stats.traits = count,
                    _ => stats.other += count,
                }
            }
        }

        stats.other = stats.total_symbols
            - stats.functions
            - stats.methods
            - stats.classes
            - stats.structs
            - stats.traits;

        Ok(stats)
    }

    /// Get callees of a symbol (what it calls), up to specified depth
    pub async fn get_callees(&self, symbol_name: &str, depth: u32) -> Result<super::CallGraphNode> {
        use super::CallGraphNode;

        let root_symbol = self.find_definition(symbol_name).await?;
        let root = match root_symbol {
            Some(s) => s,
            None => {
                return Ok(CallGraphNode {
                    name: symbol_name.to_string(),
                    qualified_name: None,
                    file_path: String::new(),
                    line: 0,
                    children: vec![],
                    depth: 0,
                });
            }
        };

        let mut result = CallGraphNode {
            name: root.name.clone(),
            qualified_name: Some(root.qualified_name.clone()),
            file_path: root.file_path.clone(),
            line: root.start_line,
            children: vec![],
            depth: 0,
        };

        if depth > 0 {
            result.children = self
                .build_callee_tree(
                    &root.relations.calls,
                    depth,
                    1,
                    &mut std::collections::HashSet::new(),
                )
                .await?;
        }

        Ok(result)
    }

    /// Get callers of a symbol (what calls it), up to specified depth
    pub async fn get_callers(&self, symbol_name: &str, depth: u32) -> Result<super::CallGraphNode> {
        use super::CallGraphNode;

        let root_symbol = self.find_definition(symbol_name).await?;
        let root = match root_symbol {
            Some(s) => s,
            None => {
                return Ok(CallGraphNode {
                    name: symbol_name.to_string(),
                    qualified_name: None,
                    file_path: String::new(),
                    line: 0,
                    children: vec![],
                    depth: 0,
                });
            }
        };

        let mut result = CallGraphNode {
            name: root.name.clone(),
            qualified_name: Some(root.qualified_name.clone()),
            file_path: root.file_path.clone(),
            line: root.start_line,
            children: vec![],
            depth: 0,
        };

        if depth > 0 {
            result.children = self
                .build_caller_tree(&root.name, depth, 1, &mut std::collections::HashSet::new())
                .await?;
        }

        Ok(result)
    }

    /// Build callee tree recursively
    async fn build_callee_tree(
        &self,
        calls: &[String],
        max_depth: u32,
        current_depth: u32,
        visited: &mut std::collections::HashSet<String>,
    ) -> Result<Vec<super::CallGraphNode>> {
        use super::CallGraphNode;

        let mut children = vec![];

        for callee_name in calls {
            if visited.contains(callee_name) {
                continue;
            }
            visited.insert(callee_name.clone());

            let symbol = self.find_definition(callee_name).await?;

            let mut node = match symbol {
                Some(s) => CallGraphNode {
                    name: s.name.clone(),
                    qualified_name: Some(s.qualified_name.clone()),
                    file_path: s.file_path.clone(),
                    line: s.start_line,
                    children: vec![],
                    depth: current_depth,
                },
                None => CallGraphNode {
                    name: callee_name.clone(),
                    qualified_name: None,
                    file_path: String::new(),
                    line: 0,
                    children: vec![],
                    depth: current_depth,
                },
            };

            if current_depth < max_depth {
                if let Some(ref s) = self.find_definition(callee_name).await? {
                    node.children = Box::pin(self.build_callee_tree(
                        &s.relations.calls,
                        max_depth,
                        current_depth + 1,
                        visited,
                    ))
                    .await?;
                }
            }

            children.push(node);
        }

        Ok(children)
    }

    /// Build caller tree recursively
    async fn build_caller_tree(
        &self,
        callee_name: &str,
        max_depth: u32,
        current_depth: u32,
        visited: &mut std::collections::HashSet<String>,
    ) -> Result<Vec<super::CallGraphNode>> {
        use super::CallGraphNode;

        let callers = self.find_callers_of(callee_name).await?;
        let mut children = vec![];

        for caller in callers {
            if visited.contains(&caller.name) {
                continue;
            }
            visited.insert(caller.name.clone());

            let mut node = CallGraphNode {
                name: caller.name.clone(),
                qualified_name: Some(caller.qualified_name.clone()),
                file_path: caller.file_path.clone(),
                line: caller.start_line,
                children: vec![],
                depth: current_depth,
            };

            if current_depth < max_depth {
                node.children = Box::pin(self.build_caller_tree(
                    &caller.name,
                    max_depth,
                    current_depth + 1,
                    visited,
                ))
                .await?;
            }

            children.push(node);
        }

        Ok(children)
    }

    /// Find all symbols that call a given function/method
    /// Optimized to use the called_by reverse index when available
    async fn find_callers_of(&self, callee_name: &str) -> Result<Vec<Symbol>> {
        if !self.collection_exists().await? {
            return Ok(vec![]);
        }

        // First, try to find the target symbol and use its called_by list
        // This is much faster than scrolling through all symbols
        if let Some(target) = self.find_definition(callee_name).await? {
            if !target.relations.called_by.is_empty() {
                // Fetch caller symbols using the reverse index
                let mut callers = Vec::new();
                for caller_name in &target.relations.called_by {
                    if let Some(caller) = self.find_definition(caller_name).await? {
                        callers.push(caller);
                    }
                }
                return Ok(callers);
            }
        }

        // Fallback: Scroll through symbols if reverse index is not populated
        // This may happen for indexes created before reverse index support
        tracing::debug!("Using fallback scroll for find_callers_of (reverse index not populated)");
        let results = self
            .client
            .scroll(
                ScrollPointsBuilder::new(&self.collection_name)
                    .with_payload(true)
                    .limit(10000),
            )
            .await?;

        let callers: Vec<Symbol> = results
            .result
            .into_iter()
            .filter_map(|p| self.payload_to_symbol(&p.payload))
            .filter(|s| {
                s.relations
                    .calls
                    .iter()
                    .any(|c| c == callee_name || c.ends_with(&format!("::{}", callee_name)))
            })
            .collect();

        Ok(callers)
    }

    /// Find all references to a symbol (symbols that call or use it)
    /// Optimized to use the called_by reverse index when available
    pub async fn find_references_to(&self, symbol_name: &str, limit: usize) -> Result<Vec<Symbol>> {
        if !self.collection_exists().await? {
            return Ok(vec![]);
        }

        // First, try to find the target symbol and use its called_by list
        // This is much faster than scrolling through all symbols
        if let Some(target) = self.find_definition(symbol_name).await? {
            if !target.relations.called_by.is_empty() {
                // Fetch reference symbols using the reverse index
                let mut references = Vec::new();
                for caller_name in target.relations.called_by.iter().take(limit) {
                    if let Some(caller) = self.find_definition(caller_name).await? {
                        references.push(caller);
                    }
                }
                return Ok(references);
            }
        }

        // Fallback: Scroll through symbols if reverse index is not populated
        tracing::debug!(
            "Using fallback scroll for find_references_to (reverse index not populated)"
        );
        let results = self
            .client
            .scroll(
                ScrollPointsBuilder::new(&self.collection_name)
                    .with_payload(true)
                    .limit(10000),
            )
            .await?;

        let references: Vec<Symbol> = results
            .result
            .into_iter()
            .filter_map(|p| self.payload_to_symbol(&p.payload))
            .filter(|s| {
                // Check if this symbol calls the target
                s.relations.calls.iter().any(|c| {
                    c == symbol_name
                        || c.ends_with(&format!("::{}", symbol_name))
                        || c.ends_with(&format!(".{}", symbol_name))
                })
            })
            .take(limit)
            .collect();

        Ok(references)
    }

    /// Find implementations of a trait or interface
    pub async fn find_implementations(
        &self,
        trait_name: &str,
        limit: usize,
    ) -> Result<Vec<Symbol>> {
        if !self.collection_exists().await? {
            return Ok(vec![]);
        }

        let results = self
            .client
            .scroll(
                ScrollPointsBuilder::new(&self.collection_name)
                    .with_payload(true)
                    .limit(10000),
            )
            .await?;

        let implementations: Vec<Symbol> = results
            .result
            .into_iter()
            .filter_map(|p| self.payload_to_symbol(&p.payload))
            .filter(|s| {
                // Check if this symbol implements the trait
                s.relations.implements.iter().any(|i| {
                    i == trait_name
                        || i.ends_with(&format!("::{}", trait_name))
                        || i.contains(trait_name)
                })
            })
            .take(limit)
            .collect();

        Ok(implementations)
    }

    /// Get traits/interfaces that a type implements
    pub async fn get_implemented_traits(&self, type_name: &str) -> Result<Vec<String>> {
        if !self.collection_exists().await? {
            return Ok(vec![]);
        }

        // First, find the type definition
        if let Some(symbol) = self.find_definition(type_name).await? {
            return Ok(symbol.relations.implements.clone());
        }

        // Also check for impl blocks that implement traits for this type
        let results = self
            .client
            .scroll(
                ScrollPointsBuilder::new(&self.collection_name)
                    .with_payload(true)
                    .limit(10000),
            )
            .await?;

        let mut traits: Vec<String> = results
            .result
            .into_iter()
            .filter_map(|p| self.payload_to_symbol(&p.payload))
            .filter(|s| {
                // Find impl blocks for this type
                s.containing_type.as_ref().is_some_and(|ct| {
                    ct == type_name
                        || ct.ends_with(&format!("::{}", type_name))
                        || ct.contains(type_name)
                })
            })
            .flat_map(|s| s.relations.implements.clone())
            .collect();

        traits.sort();
        traits.dedup();
        Ok(traits)
    }

    /// Find type implementations matching a pattern (e.g., "impl From", "impl Iterator")
    pub async fn find_type_implementations(
        &self,
        pattern: &str,
        limit: usize,
    ) -> Result<Vec<Symbol>> {
        if !self.collection_exists().await? {
            return Ok(vec![]);
        }

        let pattern_lower = pattern.to_lowercase();

        let results = self
            .client
            .scroll(
                ScrollPointsBuilder::new(&self.collection_name)
                    .with_payload(true)
                    .limit(10000),
            )
            .await?;

        let implementations: Vec<Symbol> = results
            .result
            .into_iter()
            .filter_map(|p| self.payload_to_symbol(&p.payload))
            .filter(|s| {
                // Match on signature, qualified_name, or implements relations
                let matches_signature = s
                    .signature
                    .as_ref()
                    .is_some_and(|sig| sig.to_lowercase().contains(&pattern_lower));

                let matches_name = s.qualified_name.to_lowercase().contains(&pattern_lower);

                let matches_implements = s
                    .relations
                    .implements
                    .iter()
                    .any(|i| i.to_lowercase().contains(&pattern_lower));

                matches_signature || matches_name || matches_implements
            })
            .take(limit)
            .collect();

        Ok(implementations)
    }

    /// Get the type hierarchy for a type (supertypes and subtypes)
    pub async fn get_type_hierarchy(
        &self,
        type_name: &str,
        direction: TypeHierarchyDirection,
        depth: u32,
    ) -> Result<TypeHierarchyNode> {
        if !self.collection_exists().await? {
            return Ok(TypeHierarchyNode {
                name: type_name.to_string(),
                kind: None,
                file_path: None,
                line: None,
                children: vec![],
                depth: 0,
            });
        }

        let root_symbol = self.find_definition(type_name).await?;
        let (kind, file_path, line) = root_symbol
            .as_ref()
            .map(|s| (Some(s.kind), Some(s.file_path.clone()), Some(s.start_line)))
            .unwrap_or((None, None, None));

        let mut result = TypeHierarchyNode {
            name: type_name.to_string(),
            kind,
            file_path,
            line,
            children: vec![],
            depth: 0,
        };

        if depth > 0 {
            match direction {
                TypeHierarchyDirection::Subtypes => {
                    result.children = self
                        .build_subtype_tree(
                            type_name,
                            depth,
                            1,
                            &mut std::collections::HashSet::new(),
                        )
                        .await?;
                }
                TypeHierarchyDirection::Supertypes => {
                    result.children = self
                        .build_supertype_tree(
                            type_name,
                            root_symbol.as_ref(),
                            depth,
                            1,
                            &mut std::collections::HashSet::new(),
                        )
                        .await?;
                }
                TypeHierarchyDirection::Both => {
                    let mut supertypes = self
                        .build_supertype_tree(
                            type_name,
                            root_symbol.as_ref(),
                            depth,
                            1,
                            &mut std::collections::HashSet::new(),
                        )
                        .await?;
                    let subtypes = self
                        .build_subtype_tree(
                            type_name,
                            depth,
                            1,
                            &mut std::collections::HashSet::new(),
                        )
                        .await?;
                    supertypes.extend(subtypes);
                    result.children = supertypes;
                }
            }
        }

        Ok(result)
    }

    /// Build subtype tree recursively (types that extend/implement this type)
    async fn build_subtype_tree(
        &self,
        type_name: &str,
        max_depth: u32,
        current_depth: u32,
        visited: &mut std::collections::HashSet<String>,
    ) -> Result<Vec<TypeHierarchyNode>> {
        if current_depth > max_depth {
            return Ok(vec![]);
        }

        let results = self
            .client
            .scroll(
                ScrollPointsBuilder::new(&self.collection_name)
                    .with_payload(true)
                    .limit(10000),
            )
            .await?;

        let subtypes: Vec<Symbol> = results
            .result
            .into_iter()
            .filter_map(|p| self.payload_to_symbol(&p.payload))
            .filter(|s| {
                // Check extends relationship
                if let Some(ref extends) = s.relations.extends {
                    if extends == type_name
                        || extends.ends_with(&format!("::{}", type_name))
                        || extends.contains(type_name)
                    {
                        return true;
                    }
                }
                // Check implements relationship
                s.relations.implements.iter().any(|i| {
                    i == type_name
                        || i.ends_with(&format!("::{}", type_name))
                        || i.contains(type_name)
                })
            })
            .collect();

        let mut children = vec![];
        for subtype in subtypes {
            if visited.contains(&subtype.name) {
                continue;
            }
            visited.insert(subtype.name.clone());

            let mut node = TypeHierarchyNode {
                name: subtype.name.clone(),
                kind: Some(subtype.kind),
                file_path: Some(subtype.file_path.clone()),
                line: Some(subtype.start_line),
                children: vec![],
                depth: current_depth,
            };

            if current_depth < max_depth {
                node.children = Box::pin(self.build_subtype_tree(
                    &subtype.name,
                    max_depth,
                    current_depth + 1,
                    visited,
                ))
                .await?;
            }

            children.push(node);
        }

        Ok(children)
    }

    /// Build supertype tree recursively (types that this type extends/implements)
    async fn build_supertype_tree(
        &self,
        type_name: &str,
        symbol: Option<&Symbol>,
        max_depth: u32,
        current_depth: u32,
        visited: &mut std::collections::HashSet<String>,
    ) -> Result<Vec<TypeHierarchyNode>> {
        if current_depth > max_depth {
            return Ok(vec![]);
        }

        let symbol = match symbol {
            Some(s) => Some(s.clone()),
            None => self.find_definition(type_name).await?,
        };

        let symbol = match symbol {
            Some(s) => s,
            None => return Ok(vec![]),
        };

        let mut children = vec![];

        // Add extends parent
        if let Some(ref extends) = symbol.relations.extends {
            if !visited.contains(extends) {
                visited.insert(extends.clone());
                let parent_symbol = self.find_definition(extends).await?;
                let mut node = TypeHierarchyNode {
                    name: extends.clone(),
                    kind: parent_symbol.as_ref().map(|s| s.kind),
                    file_path: parent_symbol.as_ref().map(|s| s.file_path.clone()),
                    line: parent_symbol.as_ref().map(|s| s.start_line),
                    children: vec![],
                    depth: current_depth,
                };

                if current_depth < max_depth {
                    node.children = Box::pin(self.build_supertype_tree(
                        extends,
                        parent_symbol.as_ref(),
                        max_depth,
                        current_depth + 1,
                        visited,
                    ))
                    .await?;
                }

                children.push(node);
            }
        }

        // Add implemented traits/interfaces
        for impl_name in &symbol.relations.implements {
            if visited.contains(impl_name) {
                continue;
            }
            visited.insert(impl_name.clone());

            let impl_symbol = self.find_definition(impl_name).await?;
            let mut node = TypeHierarchyNode {
                name: impl_name.clone(),
                kind: impl_symbol.as_ref().map(|s| s.kind),
                file_path: impl_symbol.as_ref().map(|s| s.file_path.clone()),
                line: impl_symbol.as_ref().map(|s| s.start_line),
                children: vec![],
                depth: current_depth,
            };

            if current_depth < max_depth {
                node.children = Box::pin(self.build_supertype_tree(
                    impl_name,
                    impl_symbol.as_ref(),
                    max_depth,
                    current_depth + 1,
                    visited,
                ))
                .await?;
            }

            children.push(node);
        }

        Ok(children)
    }

    /// Find generic type instantiations (e.g., find all uses of Vec<T> with specific T)
    pub async fn find_generic_instantiations(
        &self,
        generic_type: &str,
        limit: usize,
    ) -> Result<Vec<GenericInstantiation>> {
        if !self.collection_exists().await? {
            return Ok(vec![]);
        }

        // Extract base type name (e.g., "Vec" from "Vec<T>")
        let base_type = if let Some(bracket_idx) = generic_type.find('<') {
            &generic_type[..bracket_idx]
        } else {
            generic_type
        };

        let results = self
            .client
            .scroll(
                ScrollPointsBuilder::new(&self.collection_name)
                    .with_payload(true)
                    .limit(10000),
            )
            .await?;

        let mut instantiations: Vec<GenericInstantiation> = Vec::new();

        for point in results.result {
            if let Some(symbol) = self.payload_to_symbol(&point.payload) {
                // Check signature for generic instantiations
                if let Some(ref sig) = symbol.signature {
                    // Find patterns like Vec<String>, Option<T>, Result<T, E>
                    let matches = self.extract_generic_uses(sig, base_type);
                    for (full_type, type_args) in matches {
                        instantiations.push(GenericInstantiation {
                            generic_type: full_type,
                            type_arguments: type_args,
                            file_path: symbol.file_path.clone(),
                            line: symbol.start_line,
                            context: sig.clone(),
                        });
                    }
                }

                // Check impl blocks for trait implementations with type parameters
                if symbol.kind == SymbolKind::Type && symbol.name.contains(base_type) {
                    if let Some(ref sig) = symbol.signature {
                        let matches = self.extract_generic_uses(sig, base_type);
                        for (full_type, type_args) in matches {
                            instantiations.push(GenericInstantiation {
                                generic_type: full_type,
                                type_arguments: type_args,
                                file_path: symbol.file_path.clone(),
                                line: symbol.start_line,
                                context: sig.clone(),
                            });
                        }
                    }
                }
            }
        }

        // Deduplicate by full type and file/line
        instantiations.sort_by(|a, b| {
            (&a.generic_type, &a.file_path, a.line).cmp(&(&b.generic_type, &b.file_path, b.line))
        });
        instantiations.dedup_by(|a, b| {
            a.generic_type == b.generic_type && a.file_path == b.file_path && a.line == b.line
        });

        Ok(instantiations.into_iter().take(limit).collect())
    }

    /// Extract generic type uses from a signature
    fn extract_generic_uses(&self, text: &str, base_type: &str) -> Vec<(String, Vec<String>)> {
        let mut results = Vec::new();
        let mut search_from = 0;

        while let Some(idx) = text[search_from..].find(base_type) {
            let abs_idx = search_from + idx;
            let after = &text[abs_idx + base_type.len()..];

            // Check if followed by <
            if after.starts_with('<') {
                if let Some(end) = self.find_matching_bracket_in(after, '<', '>') {
                    let full_type = format!("{}{}", base_type, &after[..=end]);
                    let args_str = &after[1..end];

                    // Parse type arguments (handle nested generics)
                    let type_args = self.parse_type_arguments(args_str);

                    results.push((full_type, type_args));
                    search_from = abs_idx + base_type.len() + end + 1;
                    continue;
                }
            }

            search_from = abs_idx + base_type.len();
        }

        results
    }

    /// Find matching bracket position
    fn find_matching_bracket_in(&self, text: &str, open: char, close: char) -> Option<usize> {
        let mut depth = 0;
        for (i, c) in text.char_indices() {
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
        None
    }

    /// Parse comma-separated type arguments, handling nested generics
    fn parse_type_arguments(&self, args: &str) -> Vec<String> {
        let mut result = Vec::new();
        let mut current = String::new();
        let mut depth = 0;

        for c in args.chars() {
            match c {
                '<' => {
                    depth += 1;
                    current.push(c);
                }
                '>' => {
                    depth -= 1;
                    current.push(c);
                }
                ',' if depth == 0 => {
                    let trimmed = current.trim();
                    if !trimmed.is_empty() {
                        result.push(trimmed.to_string());
                    }
                    current.clear();
                }
                _ => {
                    current.push(c);
                }
            }
        }

        let trimmed = current.trim();
        if !trimmed.is_empty() {
            result.push(trimmed.to_string());
        }

        result
    }

    /// Perform impact analysis on a symbol - find all symbols that would be affected by changes
    pub async fn impact_analysis(
        &self,
        symbol_name: &str,
        depth: u32,
    ) -> Result<ImpactAnalysisResult> {
        let mut affected_symbols = Vec::new();
        let mut visited = std::collections::HashSet::new();

        // Find the root symbol
        let root_symbol = self.find_definition(symbol_name).await?;
        let root = match root_symbol {
            Some(s) => s,
            None => {
                return Ok(ImpactAnalysisResult {
                    symbol: symbol_name.to_string(),
                    direct_callers: vec![],
                    transitive_callers: vec![],
                    affected_files: vec![],
                    impact_score: 0.0,
                });
            }
        };

        // Get direct callers
        let direct_callers = self.find_callers_of(symbol_name).await?;
        for caller in &direct_callers {
            affected_symbols.push(AffectedSymbol {
                name: caller.qualified_name.clone(),
                file_path: caller.file_path.clone(),
                line: caller.start_line,
                depth: 1,
                impact_type: ImpactType::DirectCaller,
            });
            visited.insert(caller.qualified_name.clone());
        }

        // Get transitive callers up to depth
        let mut transitive_callers = Vec::new();
        if depth > 1 {
            self.collect_transitive_callers(
                &direct_callers,
                depth,
                2,
                &mut visited,
                &mut transitive_callers,
            )
            .await?;
        }

        // Collect affected files
        let mut affected_files: Vec<String> = affected_symbols
            .iter()
            .chain(transitive_callers.iter())
            .map(|s| s.file_path.clone())
            .collect();
        affected_files.push(root.file_path.clone());
        affected_files.sort();
        affected_files.dedup();

        // Calculate impact score (0.0 - 1.0)
        let total_affected = affected_symbols.len() + transitive_callers.len();
        let impact_score = if total_affected == 0 {
            0.0
        } else {
            (total_affected as f32 / 100.0).min(1.0) // Normalize to 0-1 range
        };

        Ok(ImpactAnalysisResult {
            symbol: root.qualified_name,
            direct_callers: affected_symbols,
            transitive_callers,
            affected_files,
            impact_score,
        })
    }

    /// Recursively collect transitive callers
    async fn collect_transitive_callers(
        &self,
        symbols: &[Symbol],
        max_depth: u32,
        current_depth: u32,
        visited: &mut std::collections::HashSet<String>,
        results: &mut Vec<AffectedSymbol>,
    ) -> Result<()> {
        if current_depth > max_depth {
            return Ok(());
        }

        for symbol in symbols {
            let callers = self.find_callers_of(&symbol.name).await?;
            let mut next_level = Vec::new();

            for caller in callers {
                if visited.contains(&caller.qualified_name) {
                    continue;
                }
                visited.insert(caller.qualified_name.clone());

                results.push(AffectedSymbol {
                    name: caller.qualified_name.clone(),
                    file_path: caller.file_path.clone(),
                    line: caller.start_line,
                    depth: current_depth,
                    impact_type: ImpactType::TransitiveCaller,
                });
                next_level.push(caller);
            }

            if !next_level.is_empty() && current_depth < max_depth {
                Box::pin(self.collect_transitive_callers(
                    &next_level,
                    max_depth,
                    current_depth + 1,
                    visited,
                    results,
                ))
                .await?;
            }
        }

        Ok(())
    }

    /// Convert a Symbol to Qdrant payload
    fn symbol_to_payload(&self, symbol: &Symbol) -> HashMap<String, QdrantValue> {
        let mut payload = HashMap::new();

        payload.insert("name".to_string(), symbol.name.clone().into());
        payload.insert(
            "qualified_name".to_string(),
            symbol.qualified_name.clone().into(),
        );
        payload.insert("kind".to_string(), symbol.kind.as_str().into());
        payload.insert("file_path".to_string(), symbol.file_path.clone().into());
        payload.insert("start_line".to_string(), (symbol.start_line as i64).into());
        payload.insert("end_line".to_string(), (symbol.end_line as i64).into());

        if let Some(ref sig) = symbol.signature {
            payload.insert("signature".to_string(), sig.clone().into());
        }

        if let Some(ref ct) = symbol.containing_type {
            payload.insert("containing_type".to_string(), ct.clone().into());
        }

        payload.insert("visibility".to_string(), symbol.visibility.as_str().into());

        // Store chunk_ids as JSON array string
        let chunk_ids_json = serde_json::to_string(&symbol.chunk_ids).unwrap_or_default();
        payload.insert("chunk_ids".to_string(), chunk_ids_json.into());

        // Store relations as JSON
        let relations_json = serde_json::to_string(&symbol.relations).unwrap_or_default();
        payload.insert("relations".to_string(), relations_json.into());

        payload
    }

    /// Convert Qdrant payload to Symbol
    fn payload_to_symbol(&self, payload: &HashMap<String, QdrantValue>) -> Option<Symbol> {
        let name = get_string(payload, "name")?;
        let qualified_name = get_string(payload, "qualified_name")?;
        let kind_str = get_string(payload, "kind")?;
        let kind = SymbolKind::parse(&kind_str)?;
        let file_path = get_string(payload, "file_path")?;
        let start_line = get_i64(payload, "start_line")? as u32;
        let end_line = get_i64(payload, "end_line")? as u32;

        let signature = get_string(payload, "signature");
        let containing_type = get_string(payload, "containing_type");

        let visibility = get_string(payload, "visibility")
            .and_then(|v| match v.as_str() {
                "public" => Some(Visibility::Public),
                "private" => Some(Visibility::Private),
                "protected" => Some(Visibility::Protected),
                "internal" => Some(Visibility::Internal),
                "crate" => Some(Visibility::Crate),
                _ => None,
            })
            .unwrap_or_default();

        let chunk_ids: Vec<String> = get_string(payload, "chunk_ids")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let relations: SymbolRelations = get_string(payload, "relations")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        Some(Symbol {
            name,
            qualified_name,
            kind,
            file_path,
            start_line,
            end_line,
            signature,
            containing_type,
            visibility,
            chunk_ids,
            relations,
        })
    }

    /// Generate embedding for text using configured provider
    async fn generate_embedding(&self, text: &str) -> Result<Vec<f32>> {
        match self.config.embedding.provider {
            EmbeddingProvider::OpenAI => self.generate_openai_embedding(text).await,
            EmbeddingProvider::FastEmbed => self.generate_fastembed_embedding(text).await,
        }
    }

    /// Public method to generate embedding for external use (e.g., symbol storage middleware)
    pub async fn generate_embedding_for_text(&self, text: &str) -> Result<Vec<f32>> {
        self.generate_embedding(text).await
    }

    async fn generate_openai_embedding(&self, text: &str) -> Result<Vec<f32>> {
        use async_openai::config::OpenAIConfig;
        use async_openai::types::{CreateEmbeddingRequestArgs, EmbeddingInput};
        use async_openai::Client;

        let mut config = OpenAIConfig::new();

        if let Some(ref api_base) = self.config.embedding.api_base {
            config = config.with_api_base(api_base);
        }

        if let Some(ref api_key) = self.config.embedding.api_key {
            config = config.with_api_key(api_key);
        }

        let client = Client::with_config(config);

        let request = CreateEmbeddingRequestArgs::default()
            .model(&self.config.embedding.model)
            .input(EmbeddingInput::String(text.to_string()))
            .build()?;

        let response = client.embeddings().create(request).await?;

        let embedding = response
            .data
            .into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("No embedding returned"))?
            .embedding;

        Ok(embedding)
    }

    async fn generate_fastembed_embedding(&self, text: &str) -> Result<Vec<f32>> {
        use swiftide::integrations::fastembed::FastEmbed;
        use swiftide::traits::EmbeddingModel;

        let model = FastEmbed::builder().build()?;
        let embeddings = model.embed(vec![text.to_string()]).await?;

        embeddings
            .into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("No embedding returned"))
    }
}

// Helper functions for extracting values from Qdrant payload
fn get_string(payload: &HashMap<String, QdrantValue>, key: &str) -> Option<String> {
    payload.get(key).and_then(|v| {
        v.kind.as_ref().and_then(|k| match k {
            qdrant_client::qdrant::value::Kind::StringValue(s) => Some(s.clone()),
            _ => None,
        })
    })
}

fn get_i64(payload: &HashMap<String, QdrantValue>, key: &str) -> Option<i64> {
    payload.get(key).and_then(|v| {
        v.kind.as_ref().and_then(|k| match k {
            qdrant_client::qdrant::value::Kind::IntegerValue(i) => Some(*i),
            _ => None,
        })
    })
}
