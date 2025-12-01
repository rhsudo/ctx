//! Symbol storage using Qdrant for persistence and semantic search

use super::{
    AffectedSymbol, ImpactAnalysisResult, ImpactType, Symbol, SymbolKind, SymbolRelations,
    SymbolSearchResult, Visibility,
};
use super::index::SymbolIndexStats;
use crate::config::{Config, EmbeddingProvider};
use anyhow::{Context, Result};
use qdrant_client::qdrant::{
    Condition, CreateCollectionBuilder, Distance, Filter, PointStruct, ScrollPointsBuilder,
    SearchPointsBuilder, UpsertPointsBuilder, VectorParamsBuilder, Value as QdrantValue,
};
use qdrant_client::Qdrant;
use std::collections::HashMap;
use uuid::Uuid;

/// Qdrant-backed symbol storage
pub struct SymbolStore {
    client: Qdrant,
    config: Config,
    collection_name: String,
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

    /// Create the symbol collection with appropriate schema
    pub async fn create_collection(&self) -> Result<()> {
        if self.collection_exists().await? {
            tracing::debug!(
                "Symbol collection {} already exists",
                self.collection_name
            );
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
        for mut symbol in all_symbols {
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
        }

        tracing::info!(
            "Built reverse call index: {} symbols updated",
            updated_count
        );
        Ok(updated_count)
    }

    /// Insert or update symbols in batch
    pub async fn upsert_symbols(&self, symbols: Vec<Symbol>, embeddings: Vec<Vec<f32>>) -> Result<u64> {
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
    pub async fn find_by_kind(&self, kind: SymbolKind, limit: usize) -> Result<Vec<SymbolSearchResult>> {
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
                self.payload_to_symbol(&p.payload).map(|s| SymbolSearchResult {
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
    pub async fn find_references(&self, name: &str, limit: usize) -> Result<Vec<SymbolSearchResult>> {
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
    pub async fn get_callees(
        &self,
        symbol_name: &str,
        depth: u32,
    ) -> Result<super::CallGraphNode> {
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
                .build_callee_tree(&root.relations.calls, depth, 1, &mut std::collections::HashSet::new())
                .await?;
        }

        Ok(result)
    }

    /// Get callers of a symbol (what calls it), up to specified depth
    pub async fn get_callers(
        &self,
        symbol_name: &str,
        depth: u32,
    ) -> Result<super::CallGraphNode> {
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
    async fn find_callers_of(&self, callee_name: &str) -> Result<Vec<Symbol>> {
        if !self.collection_exists().await? {
            return Ok(vec![]);
        }

        // Scroll through symbols and check if any call the target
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
            .filter(|s| s.relations.calls.iter().any(|c| c == callee_name || c.ends_with(&format!("::{}", callee_name))))
            .collect();

        Ok(callers)
    }

    /// Find all references to a symbol (symbols that call or use it)
    pub async fn find_references_to(&self, symbol_name: &str, limit: usize) -> Result<Vec<Symbol>> {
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
    pub async fn find_implementations(&self, trait_name: &str, limit: usize) -> Result<Vec<Symbol>> {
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

        payload.insert(
            "visibility".to_string(),
            symbol.visibility.as_str().into(),
        );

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
        let kind = SymbolKind::from_str(&kind_str)?;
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
