//! Configuration management for ctx
//!
//! This module provides core configuration types used across all ctx packages.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Core configuration structure
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub indexing: IndexingConfig,

    #[serde(default)]
    pub embedding: EmbeddingConfig,

    #[serde(default)]
    pub chat: Option<ChatConfig>,

    #[serde(default)]
    pub qdrant: QdrantConfig,

    #[serde(default)]
    pub query: QueryConfig,
}

/// Indexing configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexingConfig {
    /// Chunk size in characters
    #[serde(default = "default_chunk_size")]
    pub chunk_size: usize,

    /// Overlap between chunks in characters
    #[serde(default = "default_chunk_overlap")]
    pub chunk_overlap: usize,

    /// File patterns to include
    #[serde(default = "default_file_patterns")]
    pub file_patterns: Vec<String>,

    /// Patterns to ignore
    #[serde(default = "default_ignore_patterns")]
    pub ignore_patterns: Vec<String>,
}

impl Default for IndexingConfig {
    fn default() -> Self {
        Self {
            chunk_size: default_chunk_size(),
            chunk_overlap: default_chunk_overlap(),
            file_patterns: default_file_patterns(),
            ignore_patterns: default_ignore_patterns(),
        }
    }
}

fn default_chunk_size() -> usize {
    512
}

fn default_chunk_overlap() -> usize {
    128
}

fn default_file_patterns() -> Vec<String> {
    vec![
        "*.rs".to_string(),
        "*.toml".to_string(),
        "*.md".to_string(),
        "*.txt".to_string(),
        "*.js".to_string(),
        "*.ts".to_string(),
        "*.jsx".to_string(),
        "*.tsx".to_string(),
        "*.py".to_string(),
        "*.go".to_string(),
        "*.java".to_string(),
        "*.c".to_string(),
        "*.cpp".to_string(),
        "*.h".to_string(),
        "*.hpp".to_string(),
        "*.cs".to_string(),
        "*.rb".to_string(),
        "*.php".to_string(),
        "*.swift".to_string(),
        "*.kt".to_string(),
        "*.scala".to_string(),
        "*.sh".to_string(),
        "*.yaml".to_string(),
        "*.yml".to_string(),
        "*.json".to_string(),
        "*.xml".to_string(),
        "*.html".to_string(),
        "*.css".to_string(),
        "*.sql".to_string(),
    ]
}

fn default_ignore_patterns() -> Vec<String> {
    vec![
        "target/".to_string(),
        "node_modules/".to_string(),
        ".git/".to_string(),
        "dist/".to_string(),
        "build/".to_string(),
        "*.min.js".to_string(),
        "*.lock".to_string(),
        "package-lock.json".to_string(),
    ]
}

/// Embedding provider selection
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub enum EmbeddingProvider {
    #[default]
    #[serde(rename = "openai")]
    OpenAI,
    #[serde(rename = "fastembed")]
    FastEmbed,
}

/// Embedding configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddingConfig {
    #[serde(default)]
    pub provider: EmbeddingProvider,

    #[serde(default = "default_embedding_model")]
    pub model: String,

    #[serde(default)]
    pub api_base: Option<String>,

    #[serde(default)]
    pub api_key: Option<String>,

    #[serde(default = "default_vector_size")]
    pub vector_size: u64,

    #[serde(default = "default_fastembed_model")]
    pub fastembed_model: String,

    #[serde(default = "default_batch_size")]
    pub batch_size: usize,

    #[serde(default)]
    pub rerank: RerankConfig,
}

impl Default for EmbeddingConfig {
    fn default() -> Self {
        Self {
            provider: EmbeddingProvider::default(),
            model: default_embedding_model(),
            api_base: None,
            api_key: None,
            vector_size: default_vector_size(),
            fastembed_model: default_fastembed_model(),
            batch_size: default_batch_size(),
            rerank: RerankConfig::default(),
        }
    }
}

fn default_embedding_model() -> String {
    "text-embedding-3-small".to_string()
}

fn default_vector_size() -> u64 {
    4096
}

fn default_fastembed_model() -> String {
    "BAAI/bge-small-en-v1.5".to_string()
}

fn default_batch_size() -> usize {
    100
}

/// Rerank provider selection
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub enum RerankProvider {
    #[serde(rename = "openai-compatible")]
    OpenAICompatible,
    #[serde(rename = "native")]
    Native,
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "disabled")]
    Disabled,
}

/// Reranking configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RerankConfig {
    #[serde(default)]
    pub enabled: bool,

    #[serde(default)]
    pub provider: RerankProvider,

    #[serde(default)]
    pub api_base: Option<String>,

    #[serde(default = "default_rerank_model")]
    pub model: String,

    #[serde(default = "default_rerank_top_k")]
    pub top_k: usize,

    #[serde(default = "default_rerank_score_threshold")]
    pub score_threshold: f64,

    #[serde(default = "default_rerank_timeout_secs")]
    pub timeout_secs: u64,
}

impl Default for RerankConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: RerankProvider::default(),
            api_base: None,
            model: default_rerank_model(),
            top_k: default_rerank_top_k(),
            score_threshold: default_rerank_score_threshold(),
            timeout_secs: default_rerank_timeout_secs(),
        }
    }
}

fn default_rerank_model() -> String {
    "default".to_string()
}

fn default_rerank_top_k() -> usize {
    20
}

fn default_rerank_score_threshold() -> f64 {
    0.0
}

fn default_rerank_timeout_secs() -> u64 {
    30
}

/// Chat/LLM configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatConfig {
    #[serde(default = "default_chat_model")]
    pub model: String,

    #[serde(default)]
    pub api_base: Option<String>,

    #[serde(default)]
    pub api_key: Option<String>,

    #[serde(default = "default_max_iterations")]
    pub max_iterations: usize,
}

impl Default for ChatConfig {
    fn default() -> Self {
        Self {
            model: default_chat_model(),
            api_base: None,
            api_key: None,
            max_iterations: default_max_iterations(),
        }
    }
}

fn default_chat_model() -> String {
    "gpt-4o-mini".to_string()
}

fn default_max_iterations() -> usize {
    3
}

/// Qdrant vector database configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QdrantConfig {
    #[serde(default = "default_qdrant_url")]
    pub url: String,

    #[serde(default)]
    pub api_key: Option<String>,
}

impl Default for QdrantConfig {
    fn default() -> Self {
        Self {
            url: default_qdrant_url(),
            api_key: None,
        }
    }
}

fn default_qdrant_url() -> String {
    "http://localhost:6333".to_string()
}

/// Query/search configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryConfig {
    #[serde(default = "default_max_results")]
    pub max_results: usize,

    #[serde(default = "default_score_threshold")]
    pub score_threshold: f64,
}

impl Default for QueryConfig {
    fn default() -> Self {
        Self {
            max_results: default_max_results(),
            score_threshold: default_score_threshold(),
        }
    }
}

fn default_max_results() -> usize {
    20
}

fn default_score_threshold() -> f64 {
    0.7
}

impl Config {
    /// Load configuration from a TOML file
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let contents = std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read config file: {}", path.display()))?;
        let config: Config = toml::from_str(&contents)
            .with_context(|| format!("Failed to parse config file: {}", path.display()))?;
        Ok(config)
    }

    /// Find and load configuration from standard locations
    pub fn load() -> Result<Self> {
        let paths = Self::config_paths();

        for path in paths {
            if path.exists() {
                return Self::from_file(&path);
            }
        }

        // Return default config if no file found
        Ok(Config::default())
    }

    /// Get list of config file paths to search (in priority order)
    pub fn config_paths() -> Vec<PathBuf> {
        let mut paths = Vec::new();

        // 1. ~/.ctx.toml (recommended)
        if let Some(home) = dirs::home_dir() {
            paths.push(home.join(".ctx.toml"));
        }

        // 2. ./ctx.toml (local override)
        paths.push(PathBuf::from("ctx.toml"));

        // 3. ~/.config/ctx/config.toml (XDG)
        if let Some(config_dir) = dirs::config_dir() {
            paths.push(config_dir.join("ctx").join("config.toml"));
        }

        paths
    }

    /// Save configuration to a file
    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let contents = toml::to_string_pretty(self)
            .context("Failed to serialize configuration")?;
        std::fs::write(path, contents)
            .with_context(|| format!("Failed to write config to {}", path.display()))?;
        Ok(())
    }
}
