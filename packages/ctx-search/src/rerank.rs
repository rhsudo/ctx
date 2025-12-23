//! Reranking service for improving search result quality
//!
//! This module provides cross-encoder reranking capabilities to improve the relevance
//! of search results. It supports multiple reranking backends:
//! - OpenAI-compatible endpoints (/v1/rerank)
//! - Native embed-rerank endpoints (/api/v1/rerank)
//! - Fallback embedding-based similarity reranking

use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tracing::{debug, info, warn};

use ctx_core::config::{RerankConfig, RerankProvider};

/// Reranking service for improving search result quality
pub struct RerankService {
    client: Client,
    config: RerankConfig,
}

/// Request format for reranking
#[derive(Debug, Clone, Serialize)]
pub struct RerankRequest {
    /// Query string to rerank against
    pub query: String,
    /// Documents to rerank
    pub documents: Vec<String>,
    /// Number of top results to return
    pub top_k: usize,
}

/// Individual reranking result
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RerankResult {
    /// Original index in the input documents array
    pub index: usize,
    /// Relevance score (higher = more relevant)
    pub score: f64,
    /// Document text (optional, depends on response format)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// OpenAI-compatible rerank response format
#[derive(Debug, Deserialize)]
struct OpenAIRerankResponse {
    #[serde(rename = "object")]
    _object: String,
    data: Vec<OpenAIRerankItem>,
    #[serde(rename = "model")]
    _model: Option<String>,
    #[serde(rename = "usage")]
    _usage: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct OpenAIRerankItem {
    index: usize,
    #[serde(rename = "relevance_score")]
    score: f64,
}

/// Native embed-rerank response format
#[derive(Debug, Deserialize)]
struct NativeRerankResponse {
    results: Vec<NativeRerankItem>,
    #[serde(rename = "backend")]
    _backend: Option<String>,
    #[serde(rename = "processing_time")]
    _processing_time: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct NativeRerankItem {
    index: usize,
    score: f64,
    text: Option<String>,
}

impl RerankService {
    /// Create a new reranking service from configuration
    pub fn from_config(config: RerankConfig, embedding_api_base: Option<&str>) -> Result<Self> {
        // Build HTTP client with configured timeout
        let client = Client::builder()
            .timeout(Duration::from_secs(config.timeout_secs))
            .build()
            .context("Failed to build reqwest client for reranking")?;

        // Validate configuration
        let api_base = config.api_base.as_deref().or(embedding_api_base);
        if config.enabled && api_base.is_none() {
            warn!("Reranking enabled but no API base URL configured, will use fallback");
        }

        Ok(Self { client, config })
    }

    /// Rerank documents using the configured provider
    ///
    /// This is the main entry point for reranking. It automatically selects
    /// the appropriate backend based on configuration and handles fallback.
    pub async fn rerank(&self, request: RerankRequest) -> Result<Vec<RerankResult>> {
        if !self.config.enabled {
            debug!("Reranking disabled, returning empty results");
            return Ok(Vec::new());
        }

        let start = std::time::Instant::now();

        let results = match self.config.provider {
            RerankProvider::OpenAICompatible => self.rerank_openai_compatible(&request).await,
            RerankProvider::Native => self.rerank_native(&request).await,
            RerankProvider::Auto => {
                // Try OpenAI-compatible first, fallback to native
                match self.rerank_openai_compatible(&request).await {
                    Ok(results) => Ok(results),
                    Err(e) => {
                        debug!("OpenAI-compatible reranking failed: {}, trying native", e);
                        self.rerank_native(&request).await
                    }
                }
            }
            RerankProvider::Disabled => {
                debug!("Reranking provider set to disabled");
                Ok(Vec::new())
            }
        };

        match results {
            Ok(mut results) => {
                let duration = start.elapsed();
                info!(
                    "Reranked {} documents to {} results in {:?}",
                    request.documents.len(),
                    results.len(),
                    duration
                );

                // Apply score threshold filtering
                results.retain(|r| r.score >= self.config.score_threshold);

                // Limit to top_k
                results.truncate(self.config.top_k.min(request.top_k));

                Ok(results)
            }
            Err(e) => {
                warn!(
                    "Reranking failed, falling back to embedding similarity: {}",
                    e
                );
                self.fallback_rerank(&request).await
            }
        }
    }

    /// Rerank using OpenAI-compatible endpoint (/v1/rerank or /v1/openai/rerank)
    async fn rerank_openai_compatible(&self, request: &RerankRequest) -> Result<Vec<RerankResult>> {
        let api_base = self.get_api_base()?;

        // Try both potential OpenAI-compatible endpoints
        let endpoints = vec![
            format!("{}/v1/rerank", api_base.trim_end_matches('/')),
            format!("{}/v1/openai/rerank", api_base.trim_end_matches('/')),
        ];

        let mut last_error = None;

        for endpoint in endpoints {
            debug!("Trying OpenAI-compatible rerank endpoint: {}", endpoint);

            // Build request body (OpenAI format uses "top_n" instead of "top_k")
            let body = serde_json::json!({
                "query": request.query,
                "documents": request.documents,
                "top_n": request.top_k,
                "model": self.config.model,
            });

            match self.client.post(&endpoint).json(&body).send().await {
                Ok(response) => {
                    let status = response.status();
                    if !status.is_success() {
                        let error_text = response.text().await.unwrap_or_default();
                        last_error = Some(anyhow!("HTTP {}: {}", status, error_text));
                        continue;
                    }

                    match response.json::<OpenAIRerankResponse>().await {
                        Ok(resp) => {
                            let results = resp
                                .data
                                .into_iter()
                                .map(|item| RerankResult {
                                    index: item.index,
                                    score: item.score,
                                    text: None,
                                })
                                .collect();
                            return Ok(results);
                        }
                        Err(e) => {
                            last_error = Some(anyhow!("Failed to parse response: {}", e));
                            continue;
                        }
                    }
                }
                Err(e) => {
                    last_error = Some(anyhow!("Request failed: {}", e));
                    continue;
                }
            }
        }

        Err(last_error.unwrap_or_else(|| anyhow!("All OpenAI-compatible endpoints failed")))
    }

    /// Rerank using native embed-rerank endpoint (/api/v1/rerank)
    async fn rerank_native(&self, request: &RerankRequest) -> Result<Vec<RerankResult>> {
        let api_base = self.get_api_base()?;
        let endpoint = format!("{}/api/v1/rerank", api_base.trim_end_matches('/'));

        debug!("Using native rerank endpoint: {}", endpoint);

        // Build request body (native format uses "passages" and "top_k")
        let body = serde_json::json!({
            "query": request.query,
            "passages": request.documents,
            "top_k": request.top_k,
        });

        let response = self
            .client
            .post(&endpoint)
            .json(&body)
            .send()
            .await
            .context("Failed to send rerank request")?;

        let status = response.status();
        if !status.is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!(
                "Rerank request failed with HTTP {}: {}",
                status,
                error_text
            ));
        }

        let resp: NativeRerankResponse = response
            .json()
            .await
            .context("Failed to parse native rerank response")?;

        let results = resp
            .results
            .into_iter()
            .map(|item| RerankResult {
                index: item.index,
                score: item.score,
                text: item.text,
            })
            .collect();

        Ok(results)
    }

    /// Fallback reranking using embedding similarity
    ///
    /// This is used when dedicated reranking endpoints are unavailable.
    /// It computes cosine similarity between query and document embeddings.
    ///
    /// Note: This requires embedding service integration which is not yet implemented.
    /// For now, this returns an error to indicate fallback is not available.
    async fn fallback_rerank(&self, _request: &RerankRequest) -> Result<Vec<RerankResult>> {
        // TODO: Implement embedding-based fallback reranking
        // This would require:
        // 1. Access to the embedding service
        // 2. Generate embedding for query
        // 3. Generate embeddings for all documents
        // 4. Compute cosine similarities
        // 5. Sort by similarity and return top_k

        warn!("Fallback embedding-based reranking not yet implemented");
        Err(anyhow!("Reranking failed and fallback not available"))
    }

    /// Get the API base URL, preferring config setting over embedding API base
    fn get_api_base(&self) -> Result<String> {
        self.config
            .api_base
            .clone()
            .ok_or_else(|| anyhow!("No API base URL configured for reranking"))
    }

    /// Check if reranking is enabled in configuration
    pub fn is_enabled(&self) -> bool {
        self.config.enabled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rerank_config_disabled_by_default() {
        let config = RerankConfig::default();
        assert!(!config.enabled);
    }

    #[test]
    fn test_rerank_request_serialization() {
        let request = RerankRequest {
            query: "test query".to_string(),
            documents: vec!["doc1".to_string(), "doc2".to_string()],
            top_k: 5,
        };

        let json = serde_json::to_string(&request).unwrap();
        assert!(json.contains("test query"));
        assert!(json.contains("doc1"));
    }

    #[test]
    fn test_rerank_result_deserialization() {
        let json = r#"{"index": 0, "score": 0.95, "text": "sample"}"#;
        let result: RerankResult = serde_json::from_str(json).unwrap();
        assert_eq!(result.index, 0);
        assert_eq!(result.score, 0.95);
        assert_eq!(result.text, Some("sample".to_string()));
    }
}
