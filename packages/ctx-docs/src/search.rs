//! Documentation search engine
//!
//! Provides semantic search over indexed documentation with:
//! - Cross-collection documentation search
//! - Header hierarchy context in results
//! - Relevance scoring

use anyhow::Result;
use async_openai::config::OpenAIConfig;
use futures::future::join_all;
use qdrant_client::qdrant::{ScrollPointsBuilder, SearchPointsBuilder};
use qdrant_client::Qdrant;
use serde::{Deserialize, Serialize};
use swiftide::integrations::fastembed::FastEmbed;
use swiftide::integrations::openai::OpenAI;
use swiftide::traits::EmbeddingModel;

use ctx_core::config::{Config, EmbeddingProvider};
use ctx_search::rerank::{RerankRequest, RerankService};

/// Search result from documentation with header hierarchy context
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocsSearchResult {
    /// Source URL or file path
    pub source: String,

    /// Content of the matching chunk
    pub content: String,

    /// Page or section title
    pub title: Option<String>,

    /// Header hierarchy (e.g., "Getting Started > Installation > Linux")
    pub header_hierarchy: Option<String>,

    /// Current section name
    pub current_section: Option<String>,

    /// Library name if available
    pub library_name: Option<String>,

    /// Relevance score
    pub score: f32,

    /// Collection this result came from
    pub collection: String,
}

/// Documentation collection info
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocsCollectionInfo {
    /// Full collection name in Qdrant
    pub name: String,

    /// User-friendly name (without prefix)
    pub display_name: String,

    /// Approximate number of chunks indexed
    pub chunk_count: Option<u64>,
}

/// Documentation search engine
pub struct DocsSearchEngine {
    config: Config,
    qdrant: Qdrant,
    openai: Option<OpenAI>,
    fastembed: Option<FastEmbed>,
    rerank_service: Option<RerankService>,
}

impl DocsSearchEngine {
    /// Create a new DocsSearchEngine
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
                    tracing::warn!("Failed to initialize reranking service for docs search: {}. Reranking will be disabled.", e);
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

    async fn embed_query(&self, query: &str) -> Result<Vec<f32>> {
        if let Some(ref fastembed) = self.fastembed {
            let embeddings = fastembed.embed(vec![query.to_string()]).await?;
            return embeddings
                .into_iter()
                .next()
                .ok_or_else(|| anyhow::anyhow!("No embedding returned from FastEmbed"));
        }

        if let Some(ref openai) = self.openai {
            let embeddings = openai.embed(vec![query.to_string()]).await?;
            return embeddings
                .into_iter()
                .next()
                .ok_or_else(|| anyhow::anyhow!("No embedding returned from OpenAI"));
        }

        anyhow::bail!("No embedding provider configured")
    }

    /// Search a specific documentation collection
    pub async fn search(
        &self,
        collection_name: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<DocsSearchResult>> {
        let full_name = format!("{}_{}", self.config.docs.collection_prefix, collection_name);

        let query_embedding = self.embed_query(query).await?;

        // Get more candidates if reranking is enabled
        let search_limit = if self.should_rerank() {
            (limit * 5).min(100) // Get 5x more candidates for reranking, cap at 100
        } else {
            limit
        };

        let search_result = self
            .qdrant
            .search_points(
                SearchPointsBuilder::new(&full_name, query_embedding, search_limit as u64)
                    .with_payload(true),
            )
            .await?;

        let results = search_result
            .result
            .into_iter()
            .map(|point| self.convert_to_docs_result(&point, collection_name))
            .collect();

        // Apply reranking if enabled
        if self.should_rerank() {
            self.apply_reranking(query, results, limit).await
        } else {
            Ok(results)
        }
    }

    /// Search across all documentation collections
    pub async fn search_all(
        &self,
        query: &str,
        limit_per_collection: usize,
    ) -> Result<Vec<DocsSearchResult>> {
        let collections = self.list_collections().await?;

        if collections.is_empty() {
            return Ok(Vec::new());
        }

        let query_embedding = self.embed_query(query).await?;

        // Get more candidates if reranking is enabled
        let search_limit = if self.should_rerank() {
            (limit_per_collection * 5).min(100)
        } else {
            limit_per_collection
        };

        let search_futures: Vec<_> = collections
            .iter()
            .map(|coll| {
                let collection_name = coll.name.clone();
                let display_name = coll.display_name.clone();
                let embedding = query_embedding.clone();
                let limit = search_limit;

                async move {
                    let result = self
                        .qdrant
                        .search_points(
                            SearchPointsBuilder::new(&collection_name, embedding, limit as u64)
                                .with_payload(true),
                        )
                        .await;
                    (display_name, result)
                }
            })
            .collect();

        let results = join_all(search_futures).await;

        let mut all_results = Vec::new();
        for (collection_name, search_result) in results {
            match search_result {
                Ok(search_result) => {
                    for point in search_result.result {
                        all_results.push(self.convert_to_docs_result(&point, &collection_name));
                    }
                }
                Err(e) => {
                    tracing::warn!("Search in {} failed: {}", collection_name, e);
                }
            }
        }

        // Sort by score descending
        all_results.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        // Apply reranking if enabled
        if self.should_rerank() {
            self.apply_reranking(query, all_results, limit_per_collection * collections.len())
                .await
        } else {
            Ok(all_results)
        }
    }

    /// List all documentation collections
    pub async fn list_collections(&self) -> Result<Vec<DocsCollectionInfo>> {
        let collections = self.qdrant.list_collections().await?;
        let prefix = format!("{}_", self.config.docs.collection_prefix);

        let mut result = Vec::new();
        for collection in collections.collections {
            let name = &collection.name;

            if name.starts_with(&prefix) {
                let display_name = name.strip_prefix(&prefix).unwrap_or(name).to_string();
                result.push(DocsCollectionInfo {
                    name: name.clone(),
                    display_name,
                    chunk_count: None, // Could be fetched with collection info
                });
            }
        }

        Ok(result)
    }

    /// Get collection chunk count
    pub async fn get_collection_stats(&self, collection_name: &str) -> Result<u64> {
        let full_name = format!("{}_{}", self.config.docs.collection_prefix, collection_name);

        let scroll_result = self
            .qdrant
            .scroll(ScrollPointsBuilder::new(&full_name).limit(1))
            .await;

        match scroll_result {
            Ok(_) => {
                // Get approximate count via collection info
                let info = self.qdrant.collection_info(&full_name).await?;
                Ok(info
                    .result
                    .map(|r| r.points_count.unwrap_or(0))
                    .unwrap_or(0))
            }
            Err(_) => Ok(0),
        }
    }

    /// Check if reranking should be applied
    fn should_rerank(&self) -> bool {
        self.config.query.rerank.docs_search
            && self.rerank_service.is_some()
            && self
                .rerank_service
                .as_ref()
                .map(|s| s.is_enabled())
                .unwrap_or(false)
    }

    /// Apply reranking to documentation search results
    async fn apply_reranking(
        &self,
        query: &str,
        results: Vec<DocsSearchResult>,
        limit: usize,
    ) -> Result<Vec<DocsSearchResult>> {
        let rerank_service = match &self.rerank_service {
            Some(service) => service,
            None => return Ok(results),
        };

        if results.is_empty() {
            return Ok(results);
        }

        // Extract document texts from results
        let documents: Vec<String> = results.iter().map(|r| r.content.clone()).collect();

        // Call rerank service
        let rerank_request = RerankRequest {
            query: query.to_string(),
            documents,
            top_k: limit.min(results.len()),
        };

        match rerank_service.rerank(rerank_request).await {
            Ok(rerank_results) => {
                // Reorder results by rerank scores
                let mut reranked_results: Vec<DocsSearchResult> = Vec::new();
                for rerank_result in rerank_results {
                    if let Some(mut original_result) = results.get(rerank_result.index).cloned() {
                        // Update score with rerank score
                        original_result.score = rerank_result.score as f32;
                        reranked_results.push(original_result);
                    }
                }
                Ok(reranked_results)
            }
            Err(e) => {
                tracing::warn!(
                    "Documentation reranking failed, returning original results: {}",
                    e
                );
                Ok(results.into_iter().take(limit).collect())
            }
        }
    }

    fn convert_to_docs_result(
        &self,
        point: &qdrant_client::qdrant::ScoredPoint,
        collection: &str,
    ) -> DocsSearchResult {
        let payload = &point.payload;

        let source = payload
            .get("source")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_default();

        let content = payload
            .get("content")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_default();

        let title = payload
            .get("title")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let header_hierarchy = payload
            .get("header_hierarchy")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let current_section = payload
            .get("current_section")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        let library_name = payload
            .get("library_name")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        DocsSearchResult {
            source,
            content,
            title,
            header_hierarchy,
            current_section,
            library_name,
            score: point.score,
            collection: collection.to_string(),
        }
    }
}

/// Format documentation search results for display
#[allow(dead_code)]
pub fn format_docs_results(results: &[DocsSearchResult]) -> String {
    let mut output = String::new();

    for (i, result) in results.iter().enumerate() {
        output.push_str(&format!("{}. ", i + 1));

        if let Some(ref lib) = result.library_name {
            output.push_str(&format!("[{}] ", lib));
        }

        if let Some(ref title) = result.title {
            output.push_str(&format!("{} ", title));
        }

        output.push_str(&format!("[score: {:.3}]\n", result.score));

        if let Some(ref hierarchy) = result.header_hierarchy {
            output.push_str(&format!("   Section: {}\n", hierarchy));
        }

        output.push_str(&format!("   Source: {}\n", result.source));
        output.push_str("   ───────────────────────────────────────\n");

        for line in result.content.lines().take(8) {
            output.push_str(&format!("   {}\n", line));
        }

        if result.content.lines().count() > 8 {
            output.push_str("   ... (truncated)\n");
        }

        output.push('\n');
    }

    output
}
