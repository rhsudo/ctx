use anyhow::Result;
use async_openai::{
    config::OpenAIConfig,
    types::{CreateEmbeddingRequestArgs, EmbeddingInput},
    Client,
};
use futures::future::join_all;
use qdrant_client::qdrant::{ScrollPointsBuilder, SearchPointsBuilder};
use qdrant_client::Qdrant;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use crate::config::Config;

/// A search result with metadata and score
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub file_path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub language: Option<String>,
    pub content: String,
    pub score: f32,
}

/// A search result with its source collection
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiSearchResult {
    pub collection: String,
    pub result: SearchResult,
}

/// Type of indexed collection
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CollectionType {
    Code,
    Logs,
}

/// Information about an indexed collection
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionInfo {
    pub name: String,
    pub index_name: String,
    pub collection_type: CollectionType,
}

/// Handles semantic search over indexed codebases
pub struct SearchEngine {
    config: Config,
    qdrant: Qdrant,
    openai: Client<OpenAIConfig>,
}

impl SearchEngine {
    pub async fn new(config: Config) -> Result<Self> {
        let qdrant = Qdrant::from_url(&config.qdrant.url).build()?;

        // Create OpenAI-compatible client with custom configuration
        let mut openai_config = OpenAIConfig::default();

        if let Some(ref api_base) = config.embedding.api_base {
            openai_config = openai_config.with_api_base(api_base);
        }

        if let Some(ref api_key) = config.embedding.api_key {
            openai_config = openai_config.with_api_key(api_key);
        }

        let openai = Client::with_config(openai_config);

        Ok(Self {
            config,
            qdrant,
            openai,
        })
    }

    /// Perform semantic search over the indexed codebase
    pub async fn search(
        &self,
        index_name: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchResult>> {
        let collection_name = format!("{}_{}", self.config.qdrant.collection_prefix, index_name);

        // Generate embedding for query
        let request = CreateEmbeddingRequestArgs::default()
            .model(&self.config.embedding.model)
            .input(EmbeddingInput::String(query.to_string()))
            .build()?;

        let response = self.openai.embeddings().create(request).await?;
        let query_embedding = response
            .data
            .into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("No embedding returned for query"))?
            .embedding;

        // Search Qdrant
        let search_result = self
            .qdrant
            .search_points(
                SearchPointsBuilder::new(&collection_name, query_embedding, limit as u64)
                    .with_payload(true),
            )
            .await?;

        // Convert results
        let mut results = Vec::new();
        for point in search_result.result {
            let payload = &point.payload;

            // Extract metadata from payload
            let file_path = payload
                .get("file_path")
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

            results.push(SearchResult {
                file_path,
                start_line,
                end_line,
                language,
                content,
                score: point.score,
            });
        }

        Ok(results)
    }

    /// Get full file content by path
    pub async fn get_file(&self, path: &str) -> Result<String> {
        let content = tokio::fs::read_to_string(path).await?;
        Ok(content)
    }

    /// Search across multiple collections simultaneously
    pub async fn search_multi(
        &self,
        index_names: &[String],
        query: &str,
        limit_per_collection: usize,
    ) -> Result<Vec<MultiSearchResult>> {
        // Generate embedding for query once
        let request = CreateEmbeddingRequestArgs::default()
            .model(&self.config.embedding.model)
            .input(EmbeddingInput::String(query.to_string()))
            .build()?;

        let response = self.openai.embeddings().create(request).await?;
        let query_embedding = response
            .data
            .into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("No embedding returned for query"))?
            .embedding;

        // Search all collections in parallel
        let search_futures: Vec<_> = index_names
            .iter()
            .map(|index_name| {
                let collection_name = format!("{}_{}", self.config.qdrant.collection_prefix, index_name);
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
                        let payload = &point.payload;
                        let file_path = payload
                            .get("file_path")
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

                        all_results.push(MultiSearchResult {
                            collection: index_name.clone(),
                            result: SearchResult {
                                file_path,
                                start_line,
                                end_line,
                                language,
                                content,
                                score: point.score,
                            },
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
            b.result.score.partial_cmp(&a.result.score).unwrap_or(std::cmp::Ordering::Equal)
        });

        Ok(all_results)
    }

    /// List all available collections (indexes)
    pub async fn list_collections(&self, filter_type: Option<CollectionType>) -> Result<Vec<CollectionInfo>> {
        let collections = self.qdrant.list_collections().await?;
        let code_prefix = format!("{}_", self.config.qdrant.collection_prefix);
        let logs_prefix = format!("{}_", self.config.logs.collection_prefix);

        let mut result = Vec::new();
        for collection in collections.collections {
            let name = &collection.name;

            let (index_name, collection_type) = if name.starts_with(&logs_prefix) {
                (name.strip_prefix(&logs_prefix).unwrap_or(name).to_string(), CollectionType::Logs)
            } else if name.starts_with(&code_prefix) {
                (name.strip_prefix(&code_prefix).unwrap_or(name).to_string(), CollectionType::Code)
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
                .get("file_path")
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

/// Format search results for display
pub fn format_results(results: &[SearchResult]) -> String {
    let mut output = String::new();

    for (i, result) in results.iter().enumerate() {
        output.push_str(&format!(
            "{}. {} (lines {}-{}) [score: {:.3}]\n",
            i + 1,
            result.file_path,
            result.start_line,
            result.end_line,
            result.score
        ));

        if let Some(lang) = &result.language {
            output.push_str(&format!("   Language: {}\n", lang));
        }

        output.push_str("   ───────────────────────────────────────\n");

        // Indent content
        for line in result.content.lines().take(10) {
            output.push_str(&format!("   {}\n", line));
        }

        if result.content.lines().count() > 10 {
            output.push_str("   ... (truncated)\n");
        }

        output.push('\n');
    }

    output
}
