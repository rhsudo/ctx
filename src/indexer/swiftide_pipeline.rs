use anyhow::Result;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use swiftide::indexing;
use swiftide::indexing::loaders::FileLoader;
use swiftide::indexing::transformers::{ChunkText, Embed};
use swiftide::integrations::fastembed::FastEmbed;
use swiftide::integrations::openai::OpenAI;
use swiftide::integrations::qdrant::Qdrant;

use crate::config::{Config, EmbeddingProvider};

use super::{FileDiscovery, IndexingSummary};

/// Pipeline implementation using Swiftide for semantic code chunking
pub struct SwiftidePipeline {
    config: Config,
}

impl SwiftidePipeline {
    pub fn new(config: Config) -> Self {
        Self { config }
    }

    /// Index a directory using Swiftide's streaming pipeline
    pub async fn index(
        &self,
        root: &Path,
        index_name: &str,
        force: bool,
    ) -> Result<IndexingSummary> {
        let start = Instant::now();

        // Discover files using existing FileDiscovery to count
        let discovery = FileDiscovery::new(self.config.indexing.clone());
        let files = discovery.discover(root)?;

        if files.is_empty() {
            return Ok(IndexingSummary {
                files_processed: 0,
                chunks_created: 0,
                errors: vec!["No files found to index".to_string()],
                duration_secs: start.elapsed().as_secs_f64(),
            });
        }

        let collection_name = format!("{}_{}", self.config.qdrant.collection_prefix, index_name);

        // Delete collection if force is specified (using qdrant-client directly)
        if force {
            let qdrant_client =
                qdrant_client::Qdrant::from_url(&self.config.qdrant.url).build()?;
            let collections = qdrant_client.list_collections().await?;
            let exists = collections
                .collections
                .iter()
                .any(|c| c.name == collection_name);
            if exists {
                tracing::info!("Deleting existing collection: {}", collection_name);
                qdrant_client.delete_collection(&collection_name).await?;
            }
        }

        // Set up Qdrant storage for Swiftide
        let qdrant = Qdrant::builder()
            .vector_size(self.config.embedding.vector_size)
            .collection_name(&collection_name)
            .build()?;

        // Track progress
        let chunks_created = Arc::new(AtomicU64::new(0));
        let chunks_counter = chunks_created.clone();
        let errors: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let errors_clone = errors.clone();

        let files_count = files.len();

        // Create pipeline based on embedding provider
        let result = match self.config.embedding.provider {
            EmbeddingProvider::OpenAI => {
                self.run_openai_pipeline(root, qdrant, chunks_counter, errors_clone)
                    .await
            }
            EmbeddingProvider::FastEmbed => {
                self.run_fastembed_pipeline(root, qdrant, chunks_counter, errors_clone)
                    .await
            }
        };

        if let Err(e) = result {
            let mut errs = errors.lock().unwrap();
            errs.push(format!("Pipeline error: {}", e));
        }

        let final_errors = errors.lock().unwrap().clone();

        Ok(IndexingSummary {
            files_processed: files_count as u64,
            chunks_created: chunks_created.load(Ordering::Relaxed),
            errors: final_errors,
            duration_secs: start.elapsed().as_secs_f64(),
        })
    }

    async fn run_openai_pipeline(
        &self,
        root: &Path,
        qdrant: Qdrant,
        chunks_counter: Arc<AtomicU64>,
        _errors: Arc<std::sync::Mutex<Vec<String>>>,
    ) -> Result<()> {
        // Save original env vars to restore later
        let original_api_base = std::env::var("OPENAI_API_BASE").ok();
        let original_api_key = std::env::var("OPENAI_API_KEY").ok();

        // Set custom API base if configured (async_openai reads from env)
        if let Some(ref api_base) = self.config.embedding.api_base {
            std::env::set_var("OPENAI_API_BASE", api_base);
            tracing::info!("Using custom embedding endpoint: {}", api_base);
        }

        // Set API key if configured
        if let Some(ref api_key) = self.config.embedding.api_key {
            std::env::set_var("OPENAI_API_KEY", api_key);
        }

        tracing::info!(
            "Using embedding model: {} (vector size: {})",
            self.config.embedding.model,
            self.config.embedding.vector_size
        );

        // Build Swiftide OpenAI integration
        let openai = OpenAI::builder()
            .default_embed_model(&self.config.embedding.model)
            .build()?;

        let chunk_size = self.config.indexing.chunk_size;

        // Build the indexing pipeline with OpenAI embeddings
        let result = indexing::Pipeline::from_loader(FileLoader::new(root))
            .then_chunk(ChunkText::from_max_characters(chunk_size))
            .then(move |node| {
                chunks_counter.fetch_add(1, Ordering::Relaxed);
                Ok(node)
            })
            .then_in_batch(Embed::new(openai.clone()))
            .then_store_with(qdrant)
            .run()
            .await;

        // Restore original env vars
        match original_api_base {
            Some(v) => std::env::set_var("OPENAI_API_BASE", v),
            None => std::env::remove_var("OPENAI_API_BASE"),
        }
        match original_api_key {
            Some(v) => std::env::set_var("OPENAI_API_KEY", v),
            None => std::env::remove_var("OPENAI_API_KEY"),
        }

        result?;
        Ok(())
    }

    async fn run_fastembed_pipeline(
        &self,
        root: &Path,
        qdrant: Qdrant,
        chunks_counter: Arc<AtomicU64>,
        _errors: Arc<std::sync::Mutex<Vec<String>>>,
    ) -> Result<()> {
        // Build FastEmbed client
        let fastembed = FastEmbed::builder().build()?;

        let chunk_size = self.config.indexing.chunk_size;

        // Build the indexing pipeline with FastEmbed
        indexing::Pipeline::from_loader(FileLoader::new(root))
            .then_chunk(ChunkText::from_max_characters(chunk_size))
            .then(move |node| {
                chunks_counter.fetch_add(1, Ordering::Relaxed);
                Ok(node)
            })
            .then_in_batch(Embed::new(fastembed.clone()))
            .then_store_with(qdrant)
            .run()
            .await?;

        Ok(())
    }

    /// Index a single file (for incremental updates)
    pub async fn index_single_file(&self, file_path: &Path, index_name: &str) -> Result<u64> {
        let collection_name = format!("{}_{}", self.config.qdrant.collection_prefix, index_name);

        // Set up Qdrant storage
        let qdrant = Qdrant::builder()
            .vector_size(self.config.embedding.vector_size)
            .collection_name(&collection_name)
            .build()?;

        let chunks_created = Arc::new(AtomicU64::new(0));
        let chunks_counter = chunks_created.clone();
        let errors: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));

        // Get parent directory for the file loader
        let parent = file_path.parent().unwrap_or(file_path);

        let result = match self.config.embedding.provider {
            EmbeddingProvider::OpenAI => {
                self.run_openai_pipeline(parent, qdrant, chunks_counter, errors.clone())
                    .await
            }
            EmbeddingProvider::FastEmbed => {
                self.run_fastembed_pipeline(parent, qdrant, chunks_counter, errors.clone())
                    .await
            }
        };

        if let Err(e) = result {
            tracing::error!("Error indexing file {}: {}", file_path.display(), e);
            return Err(e);
        }

        let count = chunks_created.load(Ordering::Relaxed);
        tracing::info!("Re-indexed {}: {} chunks", file_path.display(), count);
        Ok(count)
    }

    /// Delete chunks for a file from the index
    pub async fn delete_file_chunks(&self, file_path: &Path, index_name: &str) -> Result<u64> {
        let collection_name = format!("{}_{}", self.config.qdrant.collection_prefix, index_name);

        // Use Qdrant client directly for deletion
        let qdrant_client = qdrant_client::Qdrant::from_url(&self.config.qdrant.url).build()?;

        // Check if collection exists
        let collections = qdrant_client.list_collections().await?;
        let exists = collections
            .collections
            .iter()
            .any(|c| c.name == collection_name);

        if !exists {
            return Ok(0);
        }

        let file_path_str = file_path.to_string_lossy().to_string();
        tracing::debug!("Deleting chunks for file: {}", file_path_str);

        // Delete points matching the file_path
        use qdrant_client::qdrant::{Condition, DeletePointsBuilder, Filter};
        let filter = Filter::must([Condition::matches("path", file_path_str.clone())]);

        qdrant_client
            .delete_points(DeletePointsBuilder::new(&collection_name).points(filter))
            .await?;

        Ok(1)
    }

    /// Remove a file from the index
    pub async fn remove_file_from_index(&self, file_path: &Path, index_name: &str) -> Result<()> {
        self.delete_file_chunks(file_path, index_name).await?;
        tracing::info!("Removed {} from index", file_path.display());
        Ok(())
    }
}
