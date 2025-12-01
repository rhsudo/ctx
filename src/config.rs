use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub indexing: IndexingConfig,

    #[serde(default)]
    pub embedding: EmbeddingConfig,

    #[serde(default)]
    pub qdrant: QdrantConfig,

    #[serde(default)]
    pub mcp: McpConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            indexing: IndexingConfig::default(),
            embedding: EmbeddingConfig::default(),
            qdrant: QdrantConfig::default(),
            mcp: McpConfig::default(),
        }
    }
}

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
    1000
}

fn default_chunk_overlap() -> usize {
    200
}

fn default_file_patterns() -> Vec<String> {
    vec![
        "*.rs".to_string(),
        "*.py".to_string(),
        "*.ts".to_string(),
        "*.tsx".to_string(),
        "*.js".to_string(),
        "*.jsx".to_string(),
        "*.go".to_string(),
        "*.java".to_string(),
        "*.c".to_string(),
        "*.cpp".to_string(),
        "*.h".to_string(),
        "*.hpp".to_string(),
        "*.rb".to_string(),
        "*.php".to_string(),
        "*.swift".to_string(),
        "*.kt".to_string(),
        "*.scala".to_string(),
        "*.md".to_string(),
        "*.txt".to_string(),
        "*.json".to_string(),
        "*.yaml".to_string(),
        "*.yml".to_string(),
        "*.toml".to_string(),
    ]
}

fn default_ignore_patterns() -> Vec<String> {
    vec![
        "target/".to_string(),
        "node_modules/".to_string(),
        ".git/".to_string(),
        ".svn/".to_string(),
        "__pycache__/".to_string(),
        "*.pyc".to_string(),
        ".venv/".to_string(),
        "venv/".to_string(),
        "dist/".to_string(),
        "build/".to_string(),
        ".idea/".to_string(),
        ".vscode/".to_string(),
        "*.lock".to_string(),
        "package-lock.json".to_string(),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddingConfig {
    /// Model name for embeddings
    #[serde(default = "default_embedding_model")]
    pub model: String,

    /// API base URL for OpenAI-compatible APIs (e.g., Ollama, LM Studio, vLLM)
    /// If not set, uses OpenAI's default API
    #[serde(default)]
    pub api_base: Option<String>,

    /// API key (can also be set via OPENAI_API_KEY env var)
    /// For local endpoints that don't require auth, set to any non-empty value
    #[serde(default)]
    pub api_key: Option<String>,

    /// Vector dimensions for the embedding model
    /// Common values: 1536 (OpenAI), 768 (many local models), 384 (smaller models)
    #[serde(default = "default_vector_size")]
    pub vector_size: u64,
}

impl Default for EmbeddingConfig {
    fn default() -> Self {
        Self {
            model: default_embedding_model(),
            api_base: None,
            api_key: None,
            vector_size: default_vector_size(),
        }
    }
}

fn default_embedding_model() -> String {
    "text-embedding-3-small".to_string()
}

fn default_vector_size() -> u64 {
    1536
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QdrantConfig {
    /// Qdrant server URL
    #[serde(default = "default_qdrant_url")]
    pub url: String,

    /// Collection name prefix
    #[serde(default = "default_collection_prefix")]
    pub collection_prefix: String,
}

impl Default for QdrantConfig {
    fn default() -> Self {
        Self {
            url: default_qdrant_url(),
            collection_prefix: default_collection_prefix(),
        }
    }
}

fn default_qdrant_url() -> String {
    "http://localhost:6334".to_string()
}

fn default_collection_prefix() -> String {
    "indexer".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpConfig {
    /// Default transport: "stdio" or "sse"
    #[serde(default = "default_transport")]
    pub transport: String,

    /// SSE server port
    #[serde(default = "default_sse_port")]
    pub sse_port: u16,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            transport: default_transport(),
            sse_port: default_sse_port(),
        }
    }
}

fn default_transport() -> String {
    "stdio".to_string()
}

fn default_sse_port() -> u16 {
    8080
}

impl Config {
    /// Load configuration from file, falling back to defaults
    pub fn load(path: Option<&Path>) -> Result<Self> {
        // Try explicit path first
        if let Some(p) = path {
            if p.exists() {
                let content = std::fs::read_to_string(p)?;
                return Ok(toml::from_str(&content)?);
            }
        }

        // Try default locations
        let default_paths = [
            Some(PathBuf::from("indexer.toml")),
            Some(PathBuf::from(".indexer.toml")),
            dirs_config_path(),
        ];

        for p in default_paths.into_iter().flatten() {
            if p.exists() {
                let content = std::fs::read_to_string(&p)?;
                tracing::info!("Loaded config from {}", p.display());
                return Ok(toml::from_str(&content)?);
            }
        }

        // Fall back to defaults
        tracing::debug!("Using default configuration");
        Ok(Self::default())
    }
}

fn dirs_config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|p| p.join("indexer").join("config.toml"))
}

// Re-export dirs for config path detection
mod dirs {
    use std::path::PathBuf;

    pub fn config_dir() -> Option<PathBuf> {
        #[cfg(target_os = "macos")]
        {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))
        }
        #[cfg(target_os = "linux")]
        {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        }
        #[cfg(target_os = "windows")]
        {
            std::env::var_os("APPDATA").map(PathBuf::from)
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            None
        }
    }
}
