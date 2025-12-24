//! SwiftideSearchEngine - Swiftide-based search implementation
//!
//! This module provides a search engine that uses Swiftide's query pipeline
//! for consistent embedding handling between indexing and querying.

use anyhow::{anyhow, Context, Result};
use async_openai::config::OpenAIConfig;
use futures::future::join_all;
use qdrant_client::qdrant::{Condition, Filter, ScrollPointsBuilder, SearchPointsBuilder};
use qdrant_client::Qdrant;
use std::collections::HashSet;
use swiftide::integrations::fastembed::FastEmbed;
use swiftide::integrations::openai::OpenAI;
use swiftide::traits::EmbeddingModel;

use ctx_core::config::{Config, EmbeddingProvider};
use ctx_core::observability::{SpanKind, TracingContext};

use super::rerank::RerankService;
use super::strategy::{
    determine_strategy, CollectionTarget, QueryContext, QuerySource, QueryStrategy,
};
use super::{
    CollectionInfo, CollectionType, FileContent, MultiSearchResult, SearchFilter, SearchResult,
};

/// Search engine using Swiftide's query pipeline
pub struct SwiftideSearchEngine {
    config: Config,
    qdrant: Qdrant,
    /// OpenAI embedding client (when using OpenAI provider)
    openai: Option<OpenAI>,
    /// FastEmbed client (when using FastEmbed provider)
    fastembed: Option<FastEmbed>,
    /// Whether to use FastEmbed override (from CLI flag)
    use_fastembed_override: bool,
    /// Reranking service for improving search result quality
    rerank_service: Option<RerankService>,
}

impl SwiftideSearchEngine {
    /// Create a new SwiftideSearchEngine
    pub async fn new(config: Config) -> Result<Self> {
        let qdrant = Qdrant::from_url(&config.qdrant.url).build()?;

        let (openai, fastembed) = match config.embedding.provider {
            EmbeddingProvider::OpenAI => {
                let openai = Self::create_openai_client(&config)?;
                (Some(openai), None)
            }
            EmbeddingProvider::FastEmbed => {
                let fastembed = FastEmbed::builder().build()?;
                (None, Some(fastembed))
            }
        };

        // Initialize reranking service if enabled
        let rerank_service = if config.embedding.rerank.enabled {
            let embedding_api_base = config.embedding.api_base.as_deref();
            match RerankService::from_config(config.embedding.rerank.clone(), embedding_api_base) {
                Ok(service) => Some(service),
                Err(e) => {
                    tracing::warn!(
                        "Failed to initialize reranking service: {}. Reranking will be disabled.",
                        e
                    );
                    None
                }
            }
        } else {
            None
        };

        Ok(Self {
            config,
            qdrant,
            openai,
            fastembed,
            use_fastembed_override: false,
            rerank_service,
        })
    }

    /// Create a new SwiftideSearchEngine with FastEmbed override
    pub async fn new_with_fastembed_override(config: Config) -> Result<Self> {
        let qdrant = Qdrant::from_url(&config.qdrant.url).build()?;
        let fastembed = FastEmbed::builder().build()?;

        // Warn if index was created with a different provider
        if config.embedding.provider != EmbeddingProvider::FastEmbed {
            tracing::warn!(
                "Using FastEmbed for queries but index may have been created with {:?}. \
                Results may be degraded due to embedding space mismatch.",
                config.embedding.provider
            );
        }

        // Initialize reranking service if enabled
        let rerank_service = if config.embedding.rerank.enabled {
            let embedding_api_base = config.embedding.api_base.as_deref();
            match RerankService::from_config(config.embedding.rerank.clone(), embedding_api_base) {
                Ok(service) => Some(service),
                Err(e) => {
                    tracing::warn!(
                        "Failed to initialize reranking service: {}. Reranking will be disabled.",
                        e
                    );
                    None
                }
            }
        } else {
            None
        };

        Ok(Self {
            config,
            qdrant,
            openai: None,
            fastembed: Some(fastembed),
            use_fastembed_override: true,
            rerank_service,
        })
    }

    fn create_openai_client(config: &Config) -> Result<OpenAI> {
        let mut openai_config = OpenAIConfig::new();

        if let Some(ref api_base) = config.embedding.api_base {
            openai_config = openai_config.with_api_base(api_base);
        }

        if let Some(ref api_key) = config.embedding.api_key {
            openai_config = openai_config.with_api_key(api_key);
        }

        Ok(OpenAI::builder()
            .client(async_openai::Client::with_config(openai_config))
            .default_embed_model(&config.embedding.model)
            .build()?)
    }

    /// Generate embeddings for a query using the configured provider
    async fn embed_query(&self, query: &str) -> Result<Vec<f32>> {
        // Use FastEmbed if override is set or if FastEmbed is the configured provider
        if self.use_fastembed_override || self.fastembed.is_some() {
            if let Some(ref fastembed) = self.fastembed {
                let embeddings = fastembed.embed(vec![query.to_string()]).await?;
                return embeddings
                    .into_iter()
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("No embedding returned from FastEmbed"));
            }
        }

        // Use OpenAI
        if let Some(ref openai) = self.openai {
            let embeddings = openai.embed(vec![query.to_string()]).await?;
            return embeddings
                .into_iter()
                .next()
                .ok_or_else(|| anyhow::anyhow!("No embedding returned from OpenAI"));
        }

        anyhow::bail!("No embedding provider configured")
    }

    /// Validate that the collection schema matches the current configuration
    ///
    /// This prevents "Not existing vector name" errors by checking if the collection
    /// was created with the same settings (sparse embeddings, vector size, etc.)
    async fn validate_collection_schema(&self, collection_name: &str) -> Result<()> {
        // Get collection info from Qdrant
        let collection_info = self
            .qdrant
            .collection_info(collection_name)
            .await
            .with_context(|| {
                format!(
                    "Collection '{}' does not exist or cannot be accessed",
                    collection_name
                )
            })?;

        let collection_config = collection_info
            .result
            .ok_or_else(|| anyhow!("Collection info missing result"))?
            .config
            .ok_or_else(|| anyhow!("Collection config missing"))?;

        // Extract collection params
        let params = collection_config
            .params
            .ok_or_else(|| anyhow!("Collection params missing"))?;

        // Check if sparse vectors are configured in the collection
        let has_sparse_vectors =
            if let Some(ref sparse_vectors_config) = params.sparse_vectors_config {
                !sparse_vectors_config.map.is_empty()
            } else {
                false
            };

        // Check if config expects sparse vectors
        let config_expects_sparse = self.config.indexing.advanced.sparse_embeddings;

        // Warn about sparse embeddings mismatch
        // We don't error here because search can handle both cases via fallback
        if config_expects_sparse && !has_sparse_vectors {
            tracing::warn!(
                "Config has sparse_embeddings=true but collection '{}' doesn't have sparse vectors. \
                 Consider re-indexing with --force to enable sparse embeddings.",
                collection_name
            );
        }

        if !config_expects_sparse && has_sparse_vectors {
            tracing::warn!(
                "Collection '{}' has sparse vectors but config has sparse_embeddings=false. \
                 Consider updating config or re-indexing.",
                collection_name
            );
        }

        // Validate vector size (from dense vectors config)
        if let Some(vectors_config) = params.vectors_config {
            use qdrant_client::qdrant::vectors_config::Config as VectorsConfigEnum;

            let collection_vector_size = match vectors_config.config {
                Some(VectorsConfigEnum::Params(params)) => params.size,
                Some(VectorsConfigEnum::ParamsMap(map)) => {
                    // Get the default dense vector size
                    map.map
                        .get("")
                        .or_else(|| map.map.values().next())
                        .map(|p| p.size)
                        .unwrap_or(0)
                }
                None => 0,
            };

            if collection_vector_size > 0
                && collection_vector_size != self.config.embedding.vector_size
            {
                return Err(anyhow!(
                    "Schema mismatch: Config has vector_size={} but collection '{}' was created with vector_size={}.\n\
                     \n\
                     To fix this, re-index with --force to recreate the collection:\n\
                     \n\
                     ctx index <path> --index {} --force\n\
                     \n\
                     This is required because the codebase is unreleased and schema changes are breaking.",
                    self.config.embedding.vector_size,
                    collection_name,
                    collection_vector_size,
                    collection_name.trim_start_matches(&format!("{}_", self.config.qdrant.collection_prefix))
                ));
            }
        }

        Ok(())
    }

    /// Perform semantic search over the indexed codebase
    pub async fn search(
        &self,
        index_name: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchResult>> {
        self.search_with_context(index_name, query, limit, &QueryContext::default())
            .await
    }

    /// Perform semantic search with explicit query context
    pub async fn search_with_context(
        &self,
        index_name: &str,
        query: &str,
        limit: usize,
        context: &QueryContext,
    ) -> Result<Vec<SearchResult>> {
        self.search_with_filters(index_name, query, limit, context, &SearchFilter::default())
            .await
    }

    /// Perform semantic search with filters for content type, language, and file patterns
    pub async fn search_with_filters(
        &self,
        index_name: &str,
        query: &str,
        limit: usize,
        context: &QueryContext,
        filter: &SearchFilter,
    ) -> Result<Vec<SearchResult>> {
        // Perform search without reranking first
        let results = self
            .search_with_filters_internal(index_name, query, limit, context, filter)
            .await?;

        // Apply reranking for codebase search if enabled
        if self.config.query.rerank.codebase_search {
            self.apply_reranking(query, results).await
        } else {
            Ok(results)
        }
    }

    /// Internal search without reranking - used by both direct search and reranking workflows
    async fn search_with_filters_internal(
        &self,
        index_name: &str,
        query: &str,
        limit: usize,
        context: &QueryContext,
        filter: &SearchFilter,
    ) -> Result<Vec<SearchResult>> {
        // Start tracing span for search operation
        let tracing_ctx = TracingContext::global();
        let span = tracing_ctx.start_trace("search_with_filters", SpanKind::Search);
        span.set_attribute("index_name", index_name);
        span.set_attribute("query", query);
        span.set_attribute("limit", limit as i64);
        span.set_attribute("query_source", format!("{:?}", context.source));
        span.set_attribute("query_target", format!("{:?}", context.target));

        let collection_name = format!("{}_{}", self.config.qdrant.collection_prefix, index_name);

        // Validate collection schema matches current config
        tracing::debug!("Validating schema for collection: {}", collection_name);
        if let Err(e) = self.validate_collection_schema(&collection_name).await {
            span.end_error(&e.to_string());
            return Err(e.context("Collection schema validation failed"));
        }
        tracing::debug!("Schema validation passed");

        // Determine query strategy based on context
        let strategy = determine_strategy(query, context);
        tracing::debug!("Using query strategy: {:?} for query: {}", strategy, query);

        // Apply query transformation if needed
        let effective_query = match strategy {
            QueryStrategy::None => query.to_string(),
            QueryStrategy::HyDE => {
                // For HyDE, we generate a hypothetical answer and use that for embedding
                // In the full implementation, this would call the LLM to generate
                // hypothetical code. For now, use the original query.
                // TODO: Implement HyDE transformation with LLM
                query.to_string()
            }
            QueryStrategy::Expansion => {
                // For expansion, we extract key terms and expand them
                // For now, use the original query.
                // TODO: Implement query expansion
                query.to_string()
            }
        };

        // Generate embedding for query
        let query_embedding = self.embed_query(&effective_query).await?;

        // Build Qdrant filter from SearchFilter
        let qdrant_filter = self.build_qdrant_filter(filter);

        // Search Qdrant
        // When collections have named vectors (due to sparse embeddings), we need to specify the vector name
        // For now, try default unnamed vector first, then fallback to "Combined" if that fails
        let query_embedding_clone = query_embedding.clone();
        let mut search_builder =
            SearchPointsBuilder::new(&collection_name, query_embedding, limit as u64)
                .with_payload(true);

        if let Some(ref f) = qdrant_filter {
            search_builder = search_builder.filter(f.clone());
        }

        // Try searching with default unnamed vector first
        let search_result = match self.qdrant.search_points(search_builder).await {
            Ok(result) => result,
            Err(e) if e.to_string().contains("Not existing vector name") => {
                // Fallback: try with named vector "Combined" (used when sparse embeddings are enabled)
                tracing::debug!("Default vector not found, trying named vector 'Combined'");
                let mut search_builder_named =
                    SearchPointsBuilder::new(&collection_name, query_embedding_clone, limit as u64)
                        .with_payload(true)
                        .vector_name("Combined");

                if let Some(f) = qdrant_filter {
                    search_builder_named = search_builder_named.filter(f);
                }

                self.qdrant.search_points(search_builder_named).await?
            }
            Err(e) => return Err(e.into()),
        };

        // Convert results
        let mut results = self.convert_search_results(search_result.result);

        // Apply post-query pattern filtering (glob patterns need client-side filtering)
        if filter.file_patterns.is_some() || filter.exclude_patterns.is_some() {
            results.retain(|r| filter.matches_result(r));
        }

        // Record results in span
        span.set_attribute("results_count", results.len() as i64);
        if let Some(first_result) = results.first() {
            span.set_attribute("top_score", first_result.score as f64);
        }
        span.end_ok();

        Ok(results)
    }

    /// Apply reranking to search results if reranking service is available
    async fn apply_reranking(
        &self,
        query: &str,
        results: Vec<SearchResult>,
    ) -> Result<Vec<SearchResult>> {
        match &self.rerank_service {
            Some(service) if service.is_enabled() => {
                use super::hybrid::HybridSearch;
                let results_clone = results.clone();
                match HybridSearch::rerank_results(service, query, results_clone, None).await {
                    Ok(reranked) => Ok(reranked),
                    Err(e) => {
                        tracing::warn!("Reranking failed, returning original results: {}", e);
                        // Return original results on reranking failure
                        Ok(results)
                    }
                }
            }
            _ => Ok(results),
        }
    }

    /// Build a Qdrant Filter from SearchFilter parameters
    fn build_qdrant_filter(&self, filter: &SearchFilter) -> Option<Filter> {
        let mut must_conditions: Vec<Condition> = Vec::new();
        let mut must_not_conditions: Vec<Condition> = Vec::new();

        // Content type inclusion filter
        if let Some(ref content_types) = filter.content_types {
            if !content_types.is_empty() {
                let condition = Condition::matches("content_type", content_types.clone());
                must_conditions.push(condition);
            }
        }

        // Content type exclusion filter
        if let Some(ref exclude_types) = filter.exclude_content_types {
            if !exclude_types.is_empty() {
                let condition = Condition::matches("content_type", exclude_types.clone());
                must_not_conditions.push(condition);
            }
        }

        // Language filter
        if let Some(ref languages) = filter.languages {
            if !languages.is_empty() {
                let condition = Condition::matches("language", languages.clone());
                must_conditions.push(condition);
            }
        }

        // Build filter if we have any conditions
        if must_conditions.is_empty() && must_not_conditions.is_empty() {
            return None;
        }

        let mut filter_builder = Filter::default();

        if !must_conditions.is_empty() {
            filter_builder.must = must_conditions;
        }

        if !must_not_conditions.is_empty() {
            filter_builder.must_not = must_not_conditions;
        }

        Some(filter_builder)
    }

    /// Search across multiple collections simultaneously
    pub async fn search_multi(
        &self,
        index_names: &[String],
        query: &str,
        limit_per_collection: usize,
    ) -> Result<Vec<MultiSearchResult>> {
        self.search_multi_with_context(
            index_names,
            query,
            limit_per_collection,
            &QueryContext::default(),
        )
        .await
    }

    /// Search across multiple collections with explicit query context
    pub async fn search_multi_with_context(
        &self,
        index_names: &[String],
        query: &str,
        limit_per_collection: usize,
        context: &QueryContext,
    ) -> Result<Vec<MultiSearchResult>> {
        // Determine query strategy based on context
        let strategy = determine_strategy(query, context);
        tracing::debug!("Using query strategy: {:?} for multi-search", strategy);

        // Generate embedding for query once
        let query_embedding = self.embed_query(query).await?;

        // Search all collections in parallel
        let search_futures: Vec<_> = index_names
            .iter()
            .map(|index_name| {
                let collection_name =
                    format!("{}_{}", self.config.qdrant.collection_prefix, index_name);
                let embedding = query_embedding.clone();
                let limit = limit_per_collection;
                async move {
                    let result = self
                        .qdrant
                        .search_points(
                            SearchPointsBuilder::new(&collection_name, embedding, limit as u64)
                                .with_payload(true),
                        )
                        .await;
                    (index_name.clone(), result)
                }
            })
            .collect();

        let results = join_all(search_futures).await;

        // Collect and merge results
        let mut all_results = Vec::new();
        for (index_name, search_result) in results {
            match search_result {
                Ok(search_result) => {
                    for point in search_result.result {
                        let result = self.convert_single_result(&point);
                        all_results.push(MultiSearchResult {
                            collection: index_name.clone(),
                            result,
                        });
                    }
                }
                Err(e) => {
                    tracing::warn!("Search in {} failed: {}", index_name, e);
                }
            }
        }

        // Sort by score descending
        all_results.sort_by(|a, b| {
            b.result
                .score
                .partial_cmp(&a.result.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        Ok(all_results)
    }

    /// Get file content by path, optionally limited to a line range
    ///
    /// # Arguments
    /// * `path` - File path to read
    /// * `start_line` - Optional 1-based start line (inclusive)
    /// * `end_line` - Optional 1-based end line (inclusive)
    ///
    /// # Returns
    /// A tuple of (content, total_lines, start_line, end_line) where start/end are the actual lines returned
    pub async fn get_file(
        &self,
        path: &str,
        start_line: Option<u32>,
        end_line: Option<u32>,
    ) -> Result<FileContent> {
        let content = tokio::fs::read_to_string(path).await?;
        let lines: Vec<&str> = content.lines().collect();
        let total_lines = lines.len() as u32;

        // Convert to 0-based indices, defaulting to full file
        let start = start_line
            .map(|l| (l.saturating_sub(1)) as usize)
            .unwrap_or(0);
        let end = end_line.map(|l| l as usize).unwrap_or(lines.len());

        // Clamp to valid range
        let start = start.min(lines.len());
        let end = end.min(lines.len()).max(start);

        let selected_lines = &lines[start..end];
        let selected_content = selected_lines.join("\n");

        Ok(FileContent {
            content: selected_content,
            total_lines,
            start_line: (start + 1) as u32, // Back to 1-based
            end_line: end as u32,           // 1-based inclusive
        })
    }

    /// List all available collections (indexes)
    pub async fn list_collections(
        &self,
        filter_type: Option<CollectionType>,
    ) -> Result<Vec<CollectionInfo>> {
        let collections = self.qdrant.list_collections().await?;
        let code_prefix = format!("{}_", self.config.qdrant.collection_prefix);
        let logs_prefix = format!("{}_", self.config.logs.collection_prefix);

        let mut result = Vec::new();
        for collection in collections.collections {
            let name = &collection.name;

            let (index_name, collection_type) = if name.starts_with(&logs_prefix) {
                (
                    name.strip_prefix(&logs_prefix).unwrap_or(name).to_string(),
                    CollectionType::Logs,
                )
            } else if name.starts_with(&code_prefix) {
                (
                    name.strip_prefix(&code_prefix).unwrap_or(name).to_string(),
                    CollectionType::Code,
                )
            } else {
                continue; // Skip unknown collections
            };

            // Apply filter if specified
            if let Some(ref filter) = filter_type {
                if &collection_type != filter {
                    continue;
                }
            }

            result.push(CollectionInfo {
                name: name.clone(),
                index_name,
                collection_type,
            });
        }

        Ok(result)
    }

    /// Discover all code index names
    pub async fn discover_indexes(&self) -> Result<Vec<String>> {
        let collections = self.list_collections(Some(CollectionType::Code)).await?;
        Ok(collections.into_iter().map(|c| c.index_name).collect())
    }

    /// List all indexed files matching an optional pattern
    pub async fn list_files(&self, index_name: &str, pattern: Option<&str>) -> Result<Vec<String>> {
        let collection_name = format!("{}_{}", self.config.qdrant.collection_prefix, index_name);

        // Scroll through all points to get unique file paths
        let scroll_result = self
            .qdrant
            .scroll(
                ScrollPointsBuilder::new(&collection_name)
                    .with_payload(true)
                    .limit(10000), // Reasonable limit
            )
            .await?;

        let mut file_paths: HashSet<String> = HashSet::new();

        for point in scroll_result.result {
            if let Some(path) = point
                .payload
                .get("path")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
            {
                file_paths.insert(path);
            }
        }

        let mut paths: Vec<String> = file_paths.into_iter().collect();

        // Apply pattern filter if provided
        if let Some(pat) = pattern {
            paths.retain(|p| glob_matches(pat, p));
        }

        paths.sort();
        Ok(paths)
    }

    /// Get a reference to the config
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Convert Qdrant search results to SearchResult structs
    fn convert_search_results(
        &self,
        points: Vec<qdrant_client::qdrant::ScoredPoint>,
    ) -> Vec<SearchResult> {
        points
            .iter()
            .map(|p| self.convert_single_result(p))
            .collect()
    }

    fn convert_single_result(&self, point: &qdrant_client::qdrant::ScoredPoint) -> SearchResult {
        let payload = &point.payload;

        // Try "path" first (current Swiftide convention), fallback to "file_path" (legacy)
        let file_path = payload
            .get("path")
            .or_else(|| payload.get("file_path"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_default();

        let start_line = payload
            .get("start_line")
            .and_then(|v| v.as_integer())
            .unwrap_or(0) as u32;

        let end_line = payload
            .get("end_line")
            .and_then(|v| v.as_integer())
            .unwrap_or(0) as u32;

        let language = payload
            .get("language")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let content = payload
            .get("content")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_default();

        let content_type = payload
            .get("content_type")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let symbol_scope = payload
            .get("symbol_scope")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let scope_kind = payload
            .get("scope_kind")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let image_path = payload
            .get("image_path")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        // Extract LLM-generated summary if present (from MetadataSummary transformer)
        let summary = payload
            .get("Summary")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        SearchResult {
            file_path,
            start_line,
            end_line,
            language,
            content,
            score: point.score,
            content_type,
            symbol_scope,
            scope_kind,
            match_reason: None,
            image_path,
            summary,
        }
    }
}

/// Simple glob pattern matching for file filtering
fn glob_matches(pattern: &str, path: &str) -> bool {
    if pattern.is_empty() {
        return true;
    }

    // Handle simple extension patterns like "*.rs"
    if pattern.starts_with("*.") {
        return path.ends_with(&pattern[1..]);
    }

    // Handle ** patterns
    if pattern.contains("**") {
        let parts: Vec<&str> = pattern.split("**").collect();
        if parts.len() == 2 {
            let prefix = parts[0].trim_matches('/');
            let suffix = parts[1].trim_matches('/');
            return (prefix.is_empty() || path.contains(prefix))
                && (suffix.is_empty() || path.ends_with(suffix));
        }
    }

    // Simple contains
    path.contains(pattern)
}

/// Builder for creating QueryContext
impl QueryContext {
    pub fn for_code_search() -> Self {
        Self {
            source: QuerySource::CodeSearch,
            target: CollectionTarget::Code,
            ..Default::default()
        }
    }

    pub fn for_ask_codebase() -> Self {
        Self {
            source: QuerySource::AskCodebase,
            target: CollectionTarget::Code,
            ..Default::default()
        }
    }

    pub fn for_debug() -> Self {
        Self {
            source: QuerySource::Debug,
            target: CollectionTarget::Code,
            ..Default::default()
        }
    }

    pub fn for_log_analysis() -> Self {
        Self {
            source: QuerySource::LogAnalysis,
            target: CollectionTarget::Code,
            ..Default::default()
        }
    }

    pub fn for_log_search() -> Self {
        Self {
            source: QuerySource::CodeSearch,
            target: CollectionTarget::Logs,
            ..Default::default()
        }
    }
}
