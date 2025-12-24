use anyhow::Result;
use async_openai::{
    config::OpenAIConfig,
    types::{CreateEmbeddingRequestArgs, EmbeddingInput},
    Client,
};
use qdrant_client::qdrant::{
    Condition, CreateCollectionBuilder, DeletePointsBuilder, Distance, Filter, PointStruct,
    UpsertPointsBuilder, VectorParamsBuilder,
};
use qdrant_client::Qdrant;
use std::path::Path;
use std::time::Instant;

use ctx_core::config::Config;
use ctx_core::observability::{SpanKind, TracingContext};

use super::progress::{IndexingProgress, ProgressConfig};
use super::{ChunkMetadata, FileDiscovery, IndexingSummary};

/// Handles the indexing pipeline
pub struct IndexingPipeline {
    config: Config,
}

impl IndexingPipeline {
    pub fn new(config: Config) -> Self {
        Self { config }
    }

    /// Create OpenAI client with custom configuration
    fn create_openai_client(&self) -> Client<OpenAIConfig> {
        let mut config_builder = OpenAIConfig::default();

        // Set custom API base if configured
        if let Some(ref api_base) = self.config.embedding.api_base {
            config_builder = config_builder.with_api_base(api_base);
        }

        // Set custom API key if configured
        if let Some(ref api_key) = self.config.embedding.api_key {
            config_builder = config_builder.with_api_key(api_key);
        }

        Client::with_config(config_builder)
    }

    /// Index a directory and store vectors in Qdrant
    ///
    /// # Arguments
    /// * `root` - Directory to index
    /// * `index_name` - Name of the index
    /// * `force` - Whether to recreate the collection
    /// * `quiet` - Suppress progress output
    pub async fn index(
        &self,
        root: &Path,
        index_name: &str,
        force: bool,
        quiet: bool,
    ) -> Result<IndexingSummary> {
        let start = Instant::now();

        // Start tracing span for the entire indexing operation
        let tracing_ctx = TracingContext::global();
        let root_span = tracing_ctx.start_trace("indexing_pipeline_index", SpanKind::Indexing);
        root_span.set_attribute("index_name", index_name);
        root_span.set_attribute("root_path", root.to_string_lossy().to_string());
        root_span.set_attribute("force", force);
        root_span.set_attribute("pipeline_type", "primitive");

        // Discover files
        let discovery_span = root_span.child("file_discovery", SpanKind::FileProcess);
        let discovery = FileDiscovery::new(self.config.indexing.clone());
        let files = match discovery.discover(root) {
            Ok(f) => {
                discovery_span.set_attribute("files_found", f.len() as i64);
                discovery_span.end_ok();
                f
            }
            Err(e) => {
                discovery_span.end_error(&e.to_string());
                root_span.end_error(&e.to_string());
                return Err(e);
            }
        };

        if files.is_empty() {
            root_span.set_attribute("result", "no_files");
            root_span.end_ok();
            return Ok(IndexingSummary {
                files_processed: 0,
                chunks_created: 0,
                symbols_extracted: 0,
                errors: vec!["No files found to index".to_string()],
                duration_secs: start.elapsed().as_secs_f64(),
            });
        }

        root_span.set_attribute("files_count", files.len() as i64);

        // Set up progress tracking with chunk-level granularity
        let progress = IndexingProgress::new(
            files.len() as u64,
            ProgressConfig {
                quiet,
                update_interval: 10,
            },
        );
        progress.set_phase("Discovering files...");

        // Set up Qdrant client
        let collection_name = format!("{}_{}", self.config.qdrant.collection_prefix, index_name);
        let qdrant_client = Qdrant::from_url(&self.config.qdrant.url).build()?;

        // Create or recreate collection
        self.ensure_collection(&qdrant_client, &collection_name, force)
            .await?;

        // Set up OpenAI-compatible client for embeddings
        let openai_client = self.create_openai_client();

        // Log embedding configuration
        if let Some(ref api_base) = self.config.embedding.api_base {
            tracing::info!("Using custom embedding endpoint: {}", api_base);
        }
        tracing::info!(
            "Using embedding model: {} (vector size: {})",
            self.config.embedding.model,
            self.config.embedding.vector_size
        );

        // Process files with chunk-level progress tracking
        let mut errors = Vec::new();
        let mut chunks_created = 0u64;

        progress.set_phase("Processing files...");

        for file in &files {
            match self
                .process_file(file, &openai_client, &qdrant_client, &collection_name)
                .await
            {
                Ok(count) => {
                    chunks_created += count;
                    // Update chunk progress for this file's chunks
                    progress.inc_chunks(count);
                }
                Err(e) => {
                    errors.push(format!("{}: {}", file.display(), e));
                }
            }
            progress.inc_file();
        }

        progress.finish("Indexing complete");

        // Record final metrics and close span
        root_span.set_attribute("chunks_created", chunks_created as i64);
        root_span.set_attribute("error_count", errors.len() as i64);

        if errors.is_empty() {
            root_span.end_ok();
        } else {
            root_span.set_attribute("has_errors", true);
            root_span.end_ok(); // Still mark as OK since we completed
        }

        Ok(IndexingSummary {
            files_processed: files.len() as u64,
            chunks_created,
            symbols_extracted: 0, // Primitive pipeline doesn't extract symbols
            errors,
            duration_secs: start.elapsed().as_secs_f64(),
        })
    }

    async fn ensure_collection(
        &self,
        client: &Qdrant,
        collection_name: &str,
        force: bool,
    ) -> Result<()> {
        let collections = client.list_collections().await?;
        let exists = collections
            .collections
            .iter()
            .any(|c| c.name == collection_name);

        if exists && force {
            tracing::info!("Deleting existing collection: {}", collection_name);
            client.delete_collection(collection_name).await?;
        }

        if !exists || force {
            tracing::info!("Creating collection: {}", collection_name);
            let vector_size = self.config.embedding.vector_size;
            client
                .create_collection(
                    CreateCollectionBuilder::new(collection_name)
                        .vectors_config(VectorParamsBuilder::new(vector_size, Distance::Cosine)),
                )
                .await?;
        }

        Ok(())
    }

    /// Result of processing a file, including chunk IDs for tracking
    async fn process_file_with_ids(
        &self,
        path: &Path,
        openai: &Client<OpenAIConfig>,
        qdrant: &Qdrant,
        collection_name: &str,
    ) -> Result<(u64, Vec<String>)> {
        // Read file content
        let content = tokio::fs::read_to_string(path).await?;
        let lines: Vec<&str> = content.lines().collect();

        // Detect language from extension
        let language = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| match e {
                "rs" => "rust",
                "py" => "python",
                "ts" | "tsx" => "typescript",
                "js" | "jsx" => "javascript",
                "go" => "go",
                "java" => "java",
                "c" | "h" => "c",
                "cpp" | "hpp" | "cc" => "cpp",
                "rb" => "ruby",
                _ => e,
            })
            .map(String::from);

        // Chunk the content
        let chunks = self.chunk_content(&content, &lines);

        if chunks.is_empty() {
            return Ok((0, vec![]));
        }

        // Generate embeddings in batches
        let mut points = Vec::new();
        let mut chunk_ids = Vec::new();
        let chunk_texts: Vec<String> = chunks.iter().map(|(text, _, _)| text.clone()).collect();

        // Generate embeddings for all chunks at once (more efficient)
        let embeddings = self.generate_embeddings(openai, &chunk_texts).await?;

        for ((chunk_content, start_line, end_line), embedding) in chunks.iter().zip(embeddings) {
            // Create metadata
            let metadata = ChunkMetadata {
                file_path: path.to_string_lossy().to_string(),
                content: chunk_content.clone(),
                start_line: *start_line,
                end_line: *end_line,
                language: language.clone(),
                content_type: Some("code".to_string()),
                symbol_scope: None,
                scope_kind: None,
            };

            // Generate UUID for this chunk
            let chunk_id = uuid::Uuid::new_v4().to_string();
            chunk_ids.push(chunk_id.clone());

            // Create point
            let point = PointStruct::new(
                chunk_id,
                embedding,
                serde_json::to_value(&metadata)?
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
            );
            points.push(point);
        }

        // Upsert points (wait for completion)
        if !points.is_empty() {
            qdrant
                .upsert_points(UpsertPointsBuilder::new(collection_name, points.clone()).wait(true))
                .await?;
        }

        Ok((points.len() as u64, chunk_ids))
    }

    async fn process_file(
        &self,
        path: &Path,
        openai: &Client<OpenAIConfig>,
        qdrant: &Qdrant,
        collection_name: &str,
    ) -> Result<u64> {
        let (count, _) = self
            .process_file_with_ids(path, openai, qdrant, collection_name)
            .await?;
        Ok(count)
    }

    /// Delete all chunks for a specific file from the index
    pub async fn delete_file_chunks(&self, file_path: &Path, index_name: &str) -> Result<u64> {
        let collection_name = format!("{}_{}", self.config.qdrant.collection_prefix, index_name);
        let qdrant_client = Qdrant::from_url(&self.config.qdrant.url).build()?;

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
        let filter = Filter::must([Condition::matches("file_path", file_path_str.clone())]);

        qdrant_client
            .delete_points(DeletePointsBuilder::new(&collection_name).points(filter))
            .await?;

        Ok(1) // We don't get the count of deleted points back, return 1 to indicate success
    }

    /// Delete specific chunks by their IDs (more efficient than filter-based deletion)
    pub async fn delete_chunks_by_ids(
        &self,
        chunk_ids: &[String],
        index_name: &str,
    ) -> Result<u64> {
        if chunk_ids.is_empty() {
            return Ok(0);
        }

        let collection_name = format!("{}_{}", self.config.qdrant.collection_prefix, index_name);
        let qdrant_client = Qdrant::from_url(&self.config.qdrant.url).build()?;

        // Check if collection exists
        let collections = qdrant_client.list_collections().await?;
        let exists = collections
            .collections
            .iter()
            .any(|c| c.name == collection_name);

        if !exists {
            return Ok(0);
        }

        tracing::debug!("Deleting {} chunks by ID", chunk_ids.len());

        // Convert string IDs to PointIds
        use qdrant_client::qdrant::PointId;
        let point_ids: Vec<PointId> = chunk_ids
            .iter()
            .map(|id| PointId::from(id.clone()))
            .collect();

        qdrant_client
            .delete_points(DeletePointsBuilder::new(&collection_name).points(point_ids))
            .await?;

        Ok(chunk_ids.len() as u64)
    }

    /// Re-index a single file (delete old chunks then insert new)
    pub async fn index_single_file(&self, file_path: &Path, index_name: &str) -> Result<u64> {
        let (count, _) = self
            .index_single_file_with_ids(file_path, index_name, None)
            .await?;
        Ok(count)
    }

    /// Re-index a single file and return chunk IDs for tracking
    /// If old_chunk_ids is provided, delete those specific chunks first (more efficient)
    pub async fn index_single_file_with_ids(
        &self,
        file_path: &Path,
        index_name: &str,
        old_chunk_ids: Option<&[String]>,
    ) -> Result<(u64, Vec<String>)> {
        let collection_name = format!("{}_{}", self.config.qdrant.collection_prefix, index_name);
        let qdrant_client = Qdrant::from_url(&self.config.qdrant.url).build()?;

        // Ensure collection exists
        self.ensure_collection(&qdrant_client, &collection_name, false)
            .await?;

        // Delete existing chunks - use IDs if available, otherwise fall back to file path filter
        if let Some(ids) = old_chunk_ids {
            if !ids.is_empty() {
                self.delete_chunks_by_ids(ids, index_name).await?;
            }
        } else {
            self.delete_file_chunks(file_path, index_name).await?;
        }

        // Create OpenAI client
        let openai_client = self.create_openai_client();

        // Process the file and get chunk IDs
        let (chunks_created, chunk_ids) = self
            .process_file_with_ids(file_path, &openai_client, &qdrant_client, &collection_name)
            .await?;

        tracing::info!(
            "Re-indexed {}: {} chunks",
            file_path.display(),
            chunks_created
        );

        Ok((chunks_created, chunk_ids))
    }

    /// Remove a file from the index (for deletion events)
    pub async fn remove_file_from_index(&self, file_path: &Path, index_name: &str) -> Result<()> {
        self.delete_file_chunks(file_path, index_name).await?;
        tracing::info!("Removed {} from index", file_path.display());
        Ok(())
    }

    /// Remove a file from the index using stored chunk IDs (more efficient)
    pub async fn remove_file_by_chunk_ids(
        &self,
        chunk_ids: &[String],
        index_name: &str,
    ) -> Result<()> {
        self.delete_chunks_by_ids(chunk_ids, index_name).await?;
        tracing::info!("Removed {} chunks from index", chunk_ids.len());
        Ok(())
    }

    async fn generate_embeddings(
        &self,
        client: &Client<OpenAIConfig>,
        texts: &[String],
    ) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(vec![]);
        }

        // Start tracing span for embedding generation
        let tracing_ctx = TracingContext::global();
        let span = tracing_ctx.start_trace("generate_embeddings", SpanKind::Embedding);
        span.set_attribute("text_count", texts.len() as i64);
        span.set_attribute("model", self.config.embedding.model.clone());

        // Estimate token count (rough approximation: ~4 chars per token)
        let total_chars: usize = texts.iter().map(|t| t.len()).sum();
        let estimated_tokens = total_chars / 4;
        span.set_attribute("estimated_tokens", estimated_tokens as i64);

        let request = CreateEmbeddingRequestArgs::default()
            .model(&self.config.embedding.model)
            .input(EmbeddingInput::StringArray(texts.to_vec()))
            .build()?;

        let response = match client.embeddings().create(request).await {
            Ok(r) => {
                span.set_attribute("embeddings_returned", r.data.len() as i64);
                span.end_ok();
                r
            }
            Err(e) => {
                span.end_error(&e.to_string());
                return Err(e.into());
            }
        };

        let mut embeddings: Vec<(usize, Vec<f32>)> = response
            .data
            .into_iter()
            .map(|e| (e.index as usize, e.embedding))
            .collect();

        // Sort by index to maintain order
        embeddings.sort_by_key(|(i, _)| *i);

        Ok(embeddings.into_iter().map(|(_, e)| e).collect())
    }

    fn chunk_content(&self, _content: &str, lines: &[&str]) -> Vec<(String, u32, u32)> {
        let chunk_size = self.config.indexing.chunk_size;
        let overlap = self.config.indexing.chunk_overlap;

        let mut chunks = Vec::new();
        let mut current_chunk = String::new();
        let mut chunk_start_line = 1u32;
        let mut current_line = 1u32;

        for line in lines {
            let line_with_newline = format!("{}\n", line);

            if current_chunk.len() + line_with_newline.len() > chunk_size
                && !current_chunk.is_empty()
            {
                // Save current chunk
                chunks.push((
                    current_chunk.trim().to_string(),
                    chunk_start_line,
                    current_line - 1,
                ));

                // Start new chunk with overlap (ensure we slice at a valid UTF-8 boundary)
                let overlap_bytes = overlap.min(current_chunk.len());
                let mut slice_start = current_chunk.len() - overlap_bytes;
                // Find nearest valid UTF-8 character boundary
                while slice_start > 0 && !current_chunk.is_char_boundary(slice_start) {
                    slice_start += 1;
                }
                current_chunk = current_chunk[slice_start..].to_string();
                chunk_start_line = current_line
                    .saturating_sub((overlap_bytes / 50) as u32)
                    .max(1);
            }

            current_chunk.push_str(&line_with_newline);
            current_line += 1;
        }

        // Don't forget the last chunk
        if !current_chunk.trim().is_empty() {
            chunks.push((
                current_chunk.trim().to_string(),
                chunk_start_line,
                current_line - 1,
            ));
        }

        chunks
    }
}
