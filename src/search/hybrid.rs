//! Hybrid search - combines semantic (embedding) search with lexical (BM25) search
//!
//! This module implements Reciprocal Rank Fusion (RRF) to merge results from
//! multiple search strategies into a unified ranked list.

use anyhow::Result;
use std::collections::HashMap;
use std::path::Path;

use super::{ProbeSearch, SearchResult};

/// RRF constant - higher values give more weight to lower-ranked results
const RRF_K: f64 = 60.0;

/// Hybrid search engine combining semantic and lexical search
pub struct HybridSearch {
    probe: ProbeSearch,
}

impl HybridSearch {
    /// Create a new hybrid search instance
    pub fn new(root_path: impl AsRef<Path>) -> Self {
        Self {
            probe: ProbeSearch::new(root_path),
        }
    }

    /// Check if lexical search is available (probe binary present)
    pub fn is_lexical_available(&self) -> bool {
        self.probe.is_available()
    }

    /// Perform lexical-only search using probe
    pub async fn lexical_search(
        &self,
        query: &str,
        limit: usize,
        file_pattern: Option<&str>,
    ) -> Result<Vec<SearchResult>> {
        let results = self.probe.lexical_search(query, limit, file_pattern).await?;
        Ok(results.into_iter().map(|r| r.to_search_result()).collect())
    }

    /// Merge semantic and lexical results using Reciprocal Rank Fusion
    ///
    /// RRF score = Σ 1 / (k + rank_i) for each ranking system i
    pub fn merge_rrf(
        &self,
        semantic_results: Vec<SearchResult>,
        lexical_results: Vec<SearchResult>,
        limit: usize,
    ) -> Vec<SearchResult> {
        let mut rrf_scores: HashMap<String, RrfEntry> = HashMap::new();

        // Process semantic results
        for (rank, result) in semantic_results.into_iter().enumerate() {
            let key = result_key(&result);
            let rrf_score = 1.0 / (RRF_K + (rank + 1) as f64);

            let entry = rrf_scores.entry(key).or_insert_with(|| RrfEntry {
                result: result.clone(),
                semantic_rank: None,
                lexical_rank: None,
                rrf_score: 0.0,
            });
            entry.semantic_rank = Some(rank + 1);
            entry.rrf_score += rrf_score;
        }

        // Process lexical results
        for (rank, result) in lexical_results.into_iter().enumerate() {
            let key = result_key(&result);
            let rrf_score = 1.0 / (RRF_K + (rank + 1) as f64);

            let entry = rrf_scores.entry(key.clone()).or_insert_with(|| RrfEntry {
                result: result.clone(),
                semantic_rank: None,
                lexical_rank: None,
                rrf_score: 0.0,
            });
            entry.lexical_rank = Some(rank + 1);
            entry.rrf_score += rrf_score;

            // If this result was only in lexical, add the match_reason
            if entry.semantic_rank.is_none() {
                entry.result.match_reason = result.match_reason;
            }
        }

        // Sort by RRF score descending
        let mut entries: Vec<RrfEntry> = rrf_scores.into_values().collect();
        entries.sort_by(|a, b| {
            b.rrf_score
                .partial_cmp(&a.rrf_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        // Take top results and add provenance info
        entries
            .into_iter()
            .take(limit)
            .map(|e| {
                let mut result = e.result;
                // Update score to normalized RRF value
                result.score = e.rrf_score as f32;

                // Add match reason showing both sources
                let reason = match (e.semantic_rank, e.lexical_rank) {
                    (Some(sr), Some(lr)) => {
                        format!("Hybrid match: semantic rank #{}, lexical rank #{}", sr, lr)
                    }
                    (Some(sr), None) => format!("Semantic match: rank #{}", sr),
                    (None, Some(lr)) => format!("Lexical match: rank #{}", lr),
                    (None, None) => "Unknown source".to_string(),
                };
                result.match_reason = Some(reason);
                result
            })
            .collect()
    }

    /// Merge semantic and lexical results with weighted combination
    ///
    /// Uses score normalization and weighted average:
    /// final_score = alpha * semantic_score + (1 - alpha) * lexical_score
    pub fn merge_weighted(
        &self,
        semantic_results: Vec<SearchResult>,
        lexical_results: Vec<SearchResult>,
        alpha: f32,
        limit: usize,
    ) -> Vec<SearchResult> {
        let mut combined: HashMap<String, WeightedEntry> = HashMap::new();

        // Normalize and process semantic results
        let max_semantic = semantic_results
            .iter()
            .map(|r| r.score)
            .fold(0.0f32, |a, b| a.max(b));

        for result in semantic_results {
            let key = result_key(&result);
            let norm_score = if max_semantic > 0.0 {
                result.score / max_semantic
            } else {
                0.0
            };

            let entry = combined.entry(key).or_insert_with(|| WeightedEntry {
                result: result.clone(),
                semantic_score: None,
                lexical_score: None,
            });
            entry.semantic_score = Some(norm_score);
        }

        // Normalize and process lexical results
        let max_lexical = lexical_results
            .iter()
            .map(|r| r.score)
            .fold(0.0f32, |a, b| a.max(b));

        for result in lexical_results {
            let key = result_key(&result);
            let norm_score = if max_lexical > 0.0 {
                result.score / max_lexical
            } else {
                0.0
            };

            let entry = combined.entry(key.clone()).or_insert_with(|| WeightedEntry {
                result: result.clone(),
                semantic_score: None,
                lexical_score: None,
            });
            entry.lexical_score = Some(norm_score);

            if entry.semantic_score.is_none() {
                entry.result.match_reason = result.match_reason;
            }
        }

        // Calculate final scores
        let mut entries: Vec<(f32, WeightedEntry)> = combined
            .into_values()
            .map(|e| {
                let sem = e.semantic_score.unwrap_or(0.0);
                let lex = e.lexical_score.unwrap_or(0.0);
                let final_score = alpha * sem + (1.0 - alpha) * lex;
                (final_score, e)
            })
            .collect();

        entries.sort_by(|a, b| {
            b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal)
        });

        entries
            .into_iter()
            .take(limit)
            .map(|(score, e)| {
                let mut result = e.result;
                result.score = score;

                let reason = match (e.semantic_score, e.lexical_score) {
                    (Some(_), Some(_)) => "Hybrid match (semantic + lexical)".to_string(),
                    (Some(_), None) => "Semantic match only".to_string(),
                    (None, Some(_)) => "Lexical match only".to_string(),
                    (None, None) => "Unknown source".to_string(),
                };
                result.match_reason = Some(reason);
                result
            })
            .collect()
    }
}

/// Entry for RRF calculation
struct RrfEntry {
    result: SearchResult,
    semantic_rank: Option<usize>,
    lexical_rank: Option<usize>,
    rrf_score: f64,
}

/// Entry for weighted combination
struct WeightedEntry {
    result: SearchResult,
    semantic_score: Option<f32>,
    lexical_score: Option<f32>,
}

/// Generate a unique key for deduplication based on file path and line range
fn result_key(result: &SearchResult) -> String {
    format!(
        "{}:{}:{}",
        result.file_path, result.start_line, result.end_line
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_result(file: &str, start: u32, end: u32, score: f32) -> SearchResult {
        SearchResult {
            file_path: file.to_string(),
            start_line: start,
            end_line: end,
            language: Some("rust".to_string()),
            content: "test content".to_string(),
            score,
            content_type: Some("code".to_string()),
            symbol_scope: None,
            scope_kind: None,
            match_reason: None,
        }
    }

    #[test]
    fn test_result_key() {
        let result = make_result("src/main.rs", 10, 20, 0.9);
        assert_eq!(result_key(&result), "src/main.rs:10:20");
    }

    #[test]
    fn test_merge_rrf_empty() {
        let hybrid = HybridSearch::new("/tmp");
        let results = hybrid.merge_rrf(vec![], vec![], 10);
        assert!(results.is_empty());
    }

    #[test]
    fn test_merge_rrf_semantic_only() {
        let hybrid = HybridSearch::new("/tmp");
        let semantic = vec![
            make_result("a.rs", 1, 10, 0.9),
            make_result("b.rs", 1, 10, 0.8),
        ];
        let results = hybrid.merge_rrf(semantic, vec![], 10);

        assert_eq!(results.len(), 2);
        assert_eq!(results[0].file_path, "a.rs");
        assert!(results[0].match_reason.as_ref().unwrap().contains("Semantic"));
    }

    #[test]
    fn test_merge_rrf_lexical_only() {
        let hybrid = HybridSearch::new("/tmp");
        let lexical = vec![
            make_result("a.rs", 1, 10, 0.9),
            make_result("b.rs", 1, 10, 0.8),
        ];
        let results = hybrid.merge_rrf(vec![], lexical, 10);

        assert_eq!(results.len(), 2);
        assert!(results[0].match_reason.as_ref().unwrap().contains("Lexical"));
    }

    #[test]
    fn test_merge_rrf_hybrid() {
        let hybrid = HybridSearch::new("/tmp");

        // Same file appears in both, should get higher RRF score
        let semantic = vec![
            make_result("common.rs", 1, 10, 0.9),
            make_result("semantic_only.rs", 1, 10, 0.8),
        ];
        let lexical = vec![
            make_result("common.rs", 1, 10, 5.0),
            make_result("lexical_only.rs", 1, 10, 4.0),
        ];

        let results = hybrid.merge_rrf(semantic, lexical, 10);

        // Common file should be ranked first due to appearing in both
        assert_eq!(results[0].file_path, "common.rs");
        assert!(results[0]
            .match_reason
            .as_ref()
            .unwrap()
            .contains("Hybrid"));
    }

    #[test]
    fn test_merge_rrf_limit() {
        let hybrid = HybridSearch::new("/tmp");
        let semantic = vec![
            make_result("a.rs", 1, 10, 0.9),
            make_result("b.rs", 1, 10, 0.8),
            make_result("c.rs", 1, 10, 0.7),
        ];

        let results = hybrid.merge_rrf(semantic, vec![], 2);
        assert_eq!(results.len(), 2);
    }

    #[test]
    fn test_merge_weighted() {
        let hybrid = HybridSearch::new("/tmp");

        let semantic = vec![make_result("a.rs", 1, 10, 1.0)];
        let lexical = vec![make_result("a.rs", 1, 10, 1.0)];

        // 50/50 weight
        let results = hybrid.merge_weighted(semantic, lexical, 0.5, 10);

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].file_path, "a.rs");
        // Normalized scores should combine
        assert!((results[0].score - 1.0).abs() < 0.01);
    }
}
