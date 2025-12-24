use anyhow::Result;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use async_openai::config::OpenAIConfig;
use swiftide::indexing;
use swiftide::indexing::loaders::FileLoader;
use swiftide::indexing::transformers::{ChunkMarkdown, ChunkText, Embed, MetadataSummary, SparseEmbed};
use swiftide::indexing::{EmbeddedField, IndexingStream, Node};
use swiftide::integrations::fastembed::FastEmbed;
use swiftide::integrations::openai::OpenAI;
use swiftide::integrations::qdrant::Qdrant;
use swiftide::integrations::treesitter::transformers::{
    ChunkCode, MetadataRefsDefsCode, OutlineCodeTreeSitter,
};
use swiftide::integrations::treesitter::CodeSplitter;
use swiftide::traits::{ChunkerTransformer, EmbeddingModel, Transformer, WithIndexingDefaults};

use ctx_core::config::{Config, EmbeddingProvider};
use ctx_core::observability::{SpanKind, TracingContext};
#[cfg(feature = "symbols")]
use ctx_symbols::SymbolExtractor;

use super::content_type::ContentTypeClassifier;
use super::language_detection::detect_language;
use super::pdf::{PdfExtractionConfig, PdfExtractor};
use super::progress::{IndexingProgress, ProgressConfig};
#[cfg(feature = "symbols")]
use super::symbol_storage::{SymbolCollector, SymbolStorageTransformer};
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
        let root_span = tracing_ctx.start_trace("swiftide_pipeline_index", SpanKind::Indexing);
        root_span.set_attribute("index_name", index_name);
        root_span.set_attribute("root_path", root.to_string_lossy().to_string());
        root_span.set_attribute("force", force);

        // Discover files using existing FileDiscovery to count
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

        tracing::info!("📁 Discovered {} files to index", files.len());
        root_span.set_attribute("files_count", files.len() as i64);

        let collection_name = format!("{}_{}", self.config.qdrant.collection_prefix, index_name);

        // Delete collection if force is specified (using qdrant-client directly)
        if force {
            let qdrant_client = qdrant_client::Qdrant::from_url(&self.config.qdrant.url).build()?;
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

        // Build Qdrant storage with optional sparse vector support
        let qdrant = self.build_qdrant_storage(&collection_name)?;

        // Set up progress tracking with chunk-level granularity
        let progress = IndexingProgress::new(
            files.len() as u64,
            ProgressConfig {
                quiet,
                update_interval: 25, // Update every 25 chunks for Swiftide
            },
        );
        progress.set_phase("Initializing pipeline...");

        // Track progress
        let chunks_created = Arc::new(AtomicU64::new(0));
        let chunks_counter = chunks_created.clone();
        let errors: Arc<std::sync::Mutex<Vec<String>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let errors_clone = errors.clone();

        let files_count = files.len();

        // Create symbol collector if symbols are enabled and the feature is compiled in
        #[cfg(feature = "symbols")]
        let symbol_collector = if self.config.symbols.enabled {
            Some(SymbolCollector::new(self.config.clone(), index_name))
        } else {
            None
        };
        #[cfg(not(feature = "symbols"))]
        let symbol_collector: Option<()> = None;

        // Create pipeline based on embedding provider
        let result = match self.config.embedding.provider {
            EmbeddingProvider::OpenAI => {
                self.run_openai_pipeline(
                    root,
                    qdrant,
                    chunks_counter,
                    errors_clone,
                    symbol_collector.clone(),
                    index_name,
                    progress.clone(),
                )
                .await
            }
            EmbeddingProvider::FastEmbed => {
                self.run_fastembed_pipeline(
                    root,
                    qdrant,
                    chunks_counter,
                    errors_clone,
                    symbol_collector.clone(),
                    index_name,
                    progress.clone(),
                )
                .await
            }
        };

        if let Err(e) = result {
            let mut errs = errors.lock().unwrap();
            errs.push(format!("Pipeline error: {}", e));
            progress.finish_with_error(&format!("Pipeline error: {}", e));
        } else {
            progress.finish("Pipeline complete");
        }

        let chunks_count = chunks_created.load(Ordering::Relaxed);
        tracing::info!(
            "📊 Indexing stats: {} files → {} chunks",
            files_count,
            chunks_count
        );

        // Persist collected symbols and build reverse call index
        #[cfg(feature = "symbols")]
        let symbols_updated = if let Some(collector) = symbol_collector {
            // First persist all collected symbols
            let symbols_count = match collector.persist().await {
                Ok(count) => {
                    tracing::info!("📊 Persisted {} symbols to symbol store", count);
                    count
                }
                Err(e) => {
                    tracing::warn!("Failed to persist symbols: {}", e);
                    0
                }
            };

            // Then build reverse call index if enabled
            if self.config.symbols.extract_calls && symbols_count > 0 {
                tracing::info!("📊 Building symbol call graph index...");
                match ctx_symbols::SymbolStore::new(self.config.clone(), index_name).await {
                    Ok(store) => match store.build_reverse_call_index().await {
                        Ok(count) => {
                            tracing::info!(
                                "✅ Symbol call graph complete: {} relationships indexed",
                                count
                            );
                            count
                        }
                        Err(e) => {
                            tracing::warn!("Failed to build reverse call index: {}", e);
                            0
                        }
                    },
                    Err(e) => {
                        tracing::warn!("Failed to connect to symbol store: {}", e);
                        0
                    }
                }
            } else {
                symbols_count
            }
        } else {
            0
        };
        #[cfg(not(feature = "symbols"))]
        let symbols_updated = 0u64;

        let final_errors = errors.lock().unwrap().clone();

        // Record final metrics and close span
        let chunks_count = chunks_created.load(Ordering::Relaxed);
        root_span.set_attribute("chunks_created", chunks_count as i64);
        root_span.set_attribute("symbols_extracted", symbols_updated as i64);
        root_span.set_attribute("error_count", final_errors.len() as i64);

        if final_errors.is_empty() {
            root_span.end_ok();
        } else {
            root_span.set_attribute("has_errors", true);
            root_span.end_ok(); // Still mark as OK since we completed, just with errors
        }

        Ok(IndexingSummary {
            files_processed: files_count as u64,
            chunks_created: chunks_count,
            symbols_extracted: symbols_updated,
            errors: final_errors,
            duration_secs: start.elapsed().as_secs_f64(),
        })
    }

    /// Build Qdrant storage configuration
    fn build_qdrant_storage(&self, collection_name: &str) -> Result<Qdrant> {
        let mut builder = Qdrant::builder()
            .vector_size(self.config.embedding.vector_size)
            .collection_name(collection_name);

        // Add sparse vector support if enabled (Phase 2)
        if self.config.indexing.advanced.sparse_embeddings {
            builder = builder.with_sparse_vector(EmbeddedField::Combined);
            tracing::info!("Sparse embeddings enabled for hybrid search");
        }

        builder.build()
    }

    /// Build an OpenAI chat client for metadata summary generation
    /// Returns None if metadata_summary is disabled or chat is not configured
    fn build_chat_client_for_summary(&self) -> Result<Option<OpenAI>> {
        if !self.config.indexing.advanced.metadata_summary {
            return Ok(None);
        }

        // Check if chat configuration exists
        let chat_config = match &self.config.chat {
            Some(config) => config,
            None => {
                tracing::warn!(
                    "metadata_summary is enabled but [chat] section is not configured. \
                    Skipping summary generation. Add [chat] configuration to enable this feature."
                );
                return Ok(None);
            }
        };

        // Build OpenAI config for chat
        let mut openai_config = OpenAIConfig::new();

        if let Some(ref api_base) = chat_config.api_base {
            openai_config = openai_config.with_api_base(api_base);
        }

        if let Some(ref api_key) = chat_config.api_key {
            openai_config = openai_config.with_api_key(api_key);
        }

        tracing::info!(
            "📝 Metadata summary enabled using chat model: {}",
            chat_config.model
        );

        let openai = OpenAI::builder()
            .client(async_openai::Client::with_config(openai_config))
            .default_prompt_model(&chat_config.model)
            .build()?;

        Ok(Some(openai))
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_openai_pipeline(
        &self,
        root: &Path,
        qdrant: Qdrant,
        chunks_counter: Arc<AtomicU64>,
        _errors: Arc<std::sync::Mutex<Vec<String>>>,
        #[cfg(feature = "symbols")] symbol_collector: Option<SymbolCollector>,
        #[cfg(not(feature = "symbols"))] _symbol_collector: Option<()>,
        index_name: &str,
        progress: IndexingProgress,
    ) -> Result<()> {
        // Validate configuration: sparse embeddings are not supported with OpenAI provider
        if self.config.indexing.advanced.sparse_embeddings {
            anyhow::bail!(
                "Sparse embeddings are not supported with the OpenAI embedding provider. \
                Set sparse_embeddings = false in [indexing.advanced] section of your config, \
                or use provider = \"fastembed\" which supports sparse embeddings."
            );
        }

        // Build OpenAIConfig with custom base URL if configured
        let mut openai_config = OpenAIConfig::new();

        if let Some(ref api_base) = self.config.embedding.api_base {
            openai_config = openai_config.with_api_base(api_base);
            tracing::info!("Using custom embedding endpoint: {}", api_base);
        }

        if let Some(ref api_key) = self.config.embedding.api_key {
            openai_config = openai_config.with_api_key(api_key);
        }

        tracing::info!(
            "Using embedding model: {} (vector size: {}, batch size: {})",
            self.config.embedding.model,
            self.config.embedding.vector_size,
            self.config.embedding.batch_size
        );

        // Log batch size configuration for embed-rerank compatibility
        if self.config.embedding.batch_size != 100
            && self
                .config
                .embedding
                .api_base
                .as_ref()
                .map(|b| b.contains("embed-rerank"))
                .unwrap_or(false)
        {
            tracing::warn!(
                "Batch size is set to {} but embed-rerank enforces max 100. \
                Consider setting batch_size = 100 in config to avoid validation errors.",
                self.config.embedding.batch_size
            );
        }

        // Build Swiftide OpenAI integration with configured client
        // Batch size is enforced via Embed::with_batch_size() in the pipeline
        let openai = OpenAI::builder()
            .client(async_openai::Client::with_config(openai_config))
            .default_embed_model(&self.config.embedding.model)
            .build()?;

        // Build chat client for metadata summary if enabled
        let chat_client = self.build_chat_client_for_summary()?;

        #[cfg(feature = "symbols")]
        let sc = symbol_collector;
        #[cfg(not(feature = "symbols"))]
        let sc: Option<()> = None;

        self.run_pipeline_with_embedder(
            root,
            qdrant,
            chunks_counter,
            openai,
            None,
            chat_client,
            sc,
            index_name,
            progress,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_fastembed_pipeline(
        &self,
        root: &Path,
        qdrant: Qdrant,
        chunks_counter: Arc<AtomicU64>,
        _errors: Arc<std::sync::Mutex<Vec<String>>>,
        #[cfg(feature = "symbols")] symbol_collector: Option<SymbolCollector>,
        #[cfg(not(feature = "symbols"))] _symbol_collector: Option<()>,
        index_name: &str,
        progress: IndexingProgress,
    ) -> Result<()> {
        tracing::info!(
            "🔢 Using FastEmbed for local embeddings (batch size: {})",
            self.config.embedding.batch_size
        );

        // Build FastEmbed client for dense embeddings
        // Batch size is enforced via Embed::with_batch_size() in the pipeline
        let fastembed = FastEmbed::builder().build()?;

        // Build sparse FastEmbed client if enabled (Phase 2)
        let sparse_fastembed = if self.config.indexing.advanced.sparse_embeddings {
            Some(FastEmbed::try_default_sparse()?)
        } else {
            None
        };

        // Build chat client for metadata summary if enabled
        let chat_client = self.build_chat_client_for_summary()?;

        #[cfg(feature = "symbols")]
        let sc = symbol_collector;
        #[cfg(not(feature = "symbols"))]
        let sc: Option<()> = None;

        self.run_pipeline_with_embedder(
            root,
            qdrant,
            chunks_counter,
            fastembed,
            sparse_fastembed,
            chat_client,
            sc,
            index_name,
            progress,
        )
        .await
    }

    /// Run the indexing pipeline with any embedder type
    #[allow(clippy::too_many_arguments)]
    async fn run_pipeline_with_embedder<E: EmbeddingModel + Clone + 'static>(
        &self,
        root: &Path,
        qdrant: Qdrant,
        chunks_counter: Arc<AtomicU64>,
        embedder: E,
        sparse_embedder: Option<FastEmbed>,
        chat_client: Option<OpenAI>,
        #[cfg(feature = "symbols")] symbol_collector: Option<SymbolCollector>,
        #[cfg(not(feature = "symbols"))] _symbol_collector: Option<()>,
        index_name: &str,
        progress: IndexingProgress,
    ) -> Result<()> {
        let advanced = &self.config.indexing.advanced;
        let chunk_size = self.config.indexing.chunk_size;
        #[cfg(feature = "symbols")]
        let symbols_enabled = self.config.symbols.enabled;
        #[cfg(not(feature = "symbols"))]
        let symbols_enabled = false;

        // Build a list of enabled features for cleaner logging
        let mut features = Vec::new();
        if advanced.code_chunking {
            features.push("AST-aware chunking");
        }
        if advanced.extract_refs_defs {
            features.push("refs/defs extraction");
        }
        if advanced.generate_outline {
            features.push("code outlines");
        }
        if advanced.sparse_embeddings {
            features.push("sparse vectors");
        }
        if symbols_enabled {
            features.push("symbol indexing");
        }
        if chat_client.is_some() {
            features.push("LLM summaries");
        }

        if features.is_empty() {
            tracing::info!(
                "⚙️ Running with default settings (chunk_size={})",
                chunk_size
            );
        } else {
            tracing::info!("⚙️ Features enabled: {}", features.join(", "));
        }

        // Note: metadata_qa and metadata_keywords require LLM at index time
        // These are opt-in features that require chat configuration
        if advanced.metadata_qa || advanced.metadata_keywords {
            tracing::info!(
                "LLM metadata features enabled (metadata_qa={}, metadata_keywords={}). \
                These require an LLM client during indexing.",
                advanced.metadata_qa,
                advanced.metadata_keywords
            );
            // TODO: Integrate Swiftide's MetadataQACode and MetadataKeywords transformers
            // when they become available, or implement custom LLM-based transformers
        }

        // Start with file loader
        let pipeline = indexing::Pipeline::from_loader(FileLoader::new(root));

        // Extract file-level outline BEFORE chunking (needs full file)
        let pipeline = if advanced.generate_outline {
            let min_size = advanced.outline_min_file_size;
            pipeline.then(OutlineExtractor::new(min_size))
        } else {
            pipeline
        };

        progress.set_phase("Chunking → code...");

        // Build PDF extraction config if PDF indexing is enabled
        let pdf_config = if self.config.pdf.enabled {
            Some(PdfExtractionConfig {
                capture_images: self.config.pdf.capture_images,
                image_dpi: self.config.pdf.image_dpi,
                image_dir: Some(self.config.pdf.image_dir.clone()),
                index_name: index_name.to_string(),
            })
        } else {
            None
        };

        // Apply chunking strategy based on configuration
        // We use a custom chunker that selects ChunkCode or ChunkText per file
        let pipeline = if advanced.code_chunking {
            let mut chunker = AdaptiveCodeChunker::new(chunk_size);
            if let Some(config) = pdf_config {
                chunker = chunker.with_pdf_config(config);
            }
            pipeline.then_chunk(chunker)
        } else {
            pipeline.then_chunk(ChunkText::from_max_characters(chunk_size))
        };

        // Log and filter out errors from chunking - don't abort the pipeline for one bad file
        let pipeline = pipeline.log_errors().filter_errors();

        // Extract line numbers from byte offset and store in metadata
        // This must happen right after chunking while we still have the byte offset
        let pipeline = pipeline.then(LineNumberExtractor::new());

        // Classify content type (code, test, docs, config, generated, data)
        let pipeline = pipeline.then(ContentTypeTransformer::new());

        // Extract symbol scope for code chunks (containing function/class)
        let pipeline = pipeline.then(SymbolScopeExtractor::new());

        // Track chunks and update progress during execution
        let progress_clone = progress.clone();
        let pipeline = pipeline.then(move |node| {
            chunks_counter.fetch_add(1, Ordering::Relaxed);
            progress_clone.inc_chunk();
            Ok(node)
        });

        // Add refs/defs extraction after chunking (works on code fragments)
        let pipeline = if advanced.extract_refs_defs {
            pipeline.then(MetadataExtractor::new())
        } else {
            pipeline
        };

        // Add symbol extraction if enabled (Phase 1 code intelligence)
        #[cfg(feature = "symbols")]
        let pipeline = if symbols_enabled {
            pipeline.then(SymbolExtractor::new())
        } else {
            pipeline
        };

        // Collect extracted symbols for later persistence to the symbol collection
        #[cfg(feature = "symbols")]
        let pipeline = if let Some(ref collector) = symbol_collector {
            pipeline.then(SymbolStorageTransformer::new(collector.clone()))
        } else {
            pipeline
        };

        // Add LLM-generated summary if chat client is available
        // This generates a 1-2 sentence description of each chunk
        let pipeline = if let Some(ref client) = chat_client {
            tracing::debug!("Adding MetadataSummary transformer to pipeline");
            pipeline
                .then(MetadataSummary::new(client.clone()).with_concurrency(4))
                .log_errors()
        } else {
            pipeline
        };

        // Track when we're entering the embedding phase
        // The phase shows immediately when the first chunk enters this stage
        let progress_clone2 = progress.clone();
        let embedding_started = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let embedding_started_clone = embedding_started.clone();
        let pipeline = pipeline.then(move |node| {
            if !embedding_started_clone.swap(true, Ordering::Relaxed) {
                progress_clone2.set_phase("Embedding → generating vectors...");
            }
            Ok(node)
        });

        // Add dense embeddings - this is where most of the time is spent
        let pipeline = pipeline
            .then_in_batch(Embed::new(embedder).with_batch_size(self.config.embedding.batch_size));

        // Add sparse embeddings if enabled (Phase 2)
        let pipeline = if let Some(sparse) = sparse_embedder {
            pipeline.then_in_batch(
                SparseEmbed::new(sparse).with_batch_size(self.config.embedding.batch_size),
            )
        } else {
            pipeline
        };

        // Update phase when we start storing (after embedding completes)
        let progress_clone3 = progress.clone();
        let storing_started = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let storing_started_clone = storing_started.clone();
        let pipeline = pipeline.then(move |node| {
            if !storing_started_clone.swap(true, Ordering::Relaxed) {
                progress_clone3.set_phase("Storing → saving to Qdrant...");
            }
            Ok(node)
        });

        // Store in Qdrant
        pipeline.then_store_with(qdrant).run().await?;

        Ok(())
    }

    /// Index a single file (for incremental updates)
    pub async fn index_single_file(&self, file_path: &Path, index_name: &str) -> Result<u64> {
        let collection_name = format!("{}_{}", self.config.qdrant.collection_prefix, index_name);

        // Set up Qdrant storage
        let qdrant = self.build_qdrant_storage(&collection_name)?;

        let chunks_created = Arc::new(AtomicU64::new(0));
        let chunks_counter = chunks_created.clone();
        let errors: Arc<std::sync::Mutex<Vec<String>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));

        // Get parent directory for the file loader
        let parent = file_path.parent().unwrap_or(file_path);

        // Use quiet progress for single file indexing
        let progress = IndexingProgress::new(
            1,
            ProgressConfig {
                quiet: true,
                update_interval: 10,
            },
        );

        // Single file indexing doesn't collect symbols (full index handles that)
        let result = match self.config.embedding.provider {
            EmbeddingProvider::OpenAI => {
                self.run_openai_pipeline(
                    parent,
                    qdrant,
                    chunks_counter,
                    errors.clone(),
                    None,
                    index_name,
                    progress,
                )
                .await
            }
            EmbeddingProvider::FastEmbed => {
                self.run_fastembed_pipeline(
                    parent,
                    qdrant,
                    chunks_counter,
                    errors.clone(),
                    None,
                    index_name,
                    progress,
                )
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

/// Adaptive code chunker that uses tree-sitter for supported languages
/// and falls back to text chunking for unsupported ones.
/// Also handles PDF files by extracting text page-by-page.
#[derive(Clone)]
struct AdaptiveCodeChunker {
    chunk_size: usize,
    pdf_enabled: bool,
    pdf_config: Option<PdfExtractionConfig>,
}

impl AdaptiveCodeChunker {
    fn new(chunk_size: usize) -> Self {
        Self {
            chunk_size,
            pdf_enabled: true,
            pdf_config: None,
        }
    }

    fn with_pdf_config(mut self, config: PdfExtractionConfig) -> Self {
        self.pdf_config = Some(config);
        self
    }

    /// Check if a language has full AST chunking support in swiftide-integrations v0.30.1
    /// Some languages have unimplemented!() panics in code_tree.rs:124 (C, C++, Elixir, HTML)
    fn has_ast_chunking_support(
        lang: &swiftide::integrations::treesitter::SupportedLanguages,
    ) -> bool {
        use swiftide::integrations::treesitter::SupportedLanguages;
        matches!(
            lang,
            SupportedLanguages::Rust
                | SupportedLanguages::Python
                | SupportedLanguages::Javascript
                | SupportedLanguages::Typescript
                | SupportedLanguages::Java
                | SupportedLanguages::Ruby
                | SupportedLanguages::Go
                | SupportedLanguages::Solidity
        )
    }

    /// Check which lines are covered by AST chunks
    fn get_covered_lines(content: &str, chunks: &[String]) -> Vec<bool> {
        let total_lines = content.lines().count();
        if total_lines == 0 {
            return Vec::new();
        }

        let mut covered = vec![false; total_lines];

        for chunk in chunks {
            let trimmed = chunk.trim();
            if trimmed.is_empty() {
                continue;
            }

            // Try to find chunk in content
            if let Some(start_pos) = content.find(trimmed) {
                let start_line = content[..start_pos].matches('\n').count();
                let chunk_lines = chunk.matches('\n').count() + 1;
                let end_line = (start_line + chunk_lines).min(total_lines);

                for item in covered
                    .iter_mut()
                    .skip(start_line)
                    .take(end_line - start_line)
                {
                    *item = true;
                }
            }
        }

        covered
    }

    /// Extract uncovered line ranges from coverage map
    fn get_uncovered_ranges(covered: &[bool]) -> Vec<(usize, usize)> {
        let mut ranges = Vec::new();
        let mut start: Option<usize> = None;

        for (idx, &is_covered) in covered.iter().enumerate() {
            if !is_covered && start.is_none() {
                start = Some(idx);
            } else if is_covered && start.is_some() {
                ranges.push((start.unwrap(), idx));
                start = None;
            }
        }

        // Handle final range
        if let Some(start_idx) = start {
            ranges.push((start_idx, covered.len()));
        }

        ranges
    }
}

#[async_trait::async_trait]
impl ChunkerTransformer for AdaptiveCodeChunker {
    async fn transform_node(&self, node: Node) -> IndexingStream {
        let path = &node.path;
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");

        // Handle PDF files specially - extract text by page
        if self.pdf_enabled && PdfExtractor::is_pdf(path) {
            tracing::debug!("Using PDF extraction for {}", path.display());
            return self.chunk_pdf(node).await;
        }

        // Use ChunkMarkdown for markdown files - respects header boundaries
        if ext == "md" || ext == "mdx" {
            tracing::debug!("Using markdown-aware chunking for {}", path.display());
            return ChunkMarkdown::from_chunk_range(100..self.chunk_size)
                .transform_node(node)
                .await;
        }

        // Detect language from file path for code files
        if let Some(lang) = detect_language(path) {
            // Check if language has full AST chunking support
            // Some languages have unimplemented!() in swiftide v0.30.1
            let has_ast_support = Self::has_ast_chunking_support(&lang);

            if !has_ast_support {
                tracing::debug!(
                    "Skipping AST chunking for {} - language {:?} has incomplete AST support in swiftide v0.30.1, using text chunking",
                    path.display(),
                    lang
                );
                // Fall back to text chunking immediately
                return ChunkText::from_max_characters(self.chunk_size)
                    .transform_node(node)
                    .await;
            }

            // Check if file content looks valid for AST parsing
            // Skip AST chunking for very small files or files that might cause issues
            let content = &node.chunk;
            let should_try_ast = content.len() >= 10 && !content.trim().is_empty();

            if should_try_ast {
                // Use ChunkCode for supported languages
                // Lower minimum to 50 chars to ensure small but important chunks (like struct definitions) are preserved
                match ChunkCode::try_for_language_and_chunk_size(lang, 50..self.chunk_size) {
                    Ok(chunker) => {
                        // Pre-check if AST chunking will produce chunks by using CodeSplitter directly
                        // This avoids the stream being empty and ensures we fall back to text chunking
                        let splitter_result = CodeSplitter::builder()
                            .try_language(lang)
                            .unwrap()
                            .chunk_size(50..self.chunk_size)
                            .build();

                        if let Ok(splitter) = splitter_result {
                            if let Ok(ast_chunks) = splitter.split(content) {
                                if !ast_chunks.is_empty() {
                                    // Check line coverage to detect gaps
                                    let covered = Self::get_covered_lines(content, &ast_chunks);
                                    let uncovered_ranges = Self::get_uncovered_ranges(&covered);

                                    if uncovered_ranges.is_empty() {
                                        // 100% coverage - use AST chunking alone
                                        tracing::debug!(
                                            "Using AST chunking for {} ({}, {} chunks, 100% coverage)",
                                            path.display(),
                                            lang,
                                            ast_chunks.len()
                                        );
                                        return chunker.transform_node(node).await;
                                    } else {
                                        // Gaps detected - use text chunking to ensure full coverage
                                        let coverage_pct = (covered.iter().filter(|&&x| x).count()
                                            * 100)
                                            / covered.len().max(1);
                                        tracing::debug!(
                                            "AST chunking has gaps for {} ({} chunks, {}% coverage, {} uncovered ranges) - falling back to text chunking for full coverage",
                                            path.display(),
                                            ast_chunks.len(),
                                            coverage_pct,
                                            uncovered_ranges.len()
                                        );
                                        // Fall through to text chunking
                                    }
                                } else {
                                    tracing::warn!(
                                        "AST chunking produced 0 chunks for {} ({} bytes, {}), falling back to text chunking",
                                        path.display(),
                                        content.len(),
                                        lang
                                    );
                                }
                            } else {
                                tracing::debug!(
                                    "AST split failed for {}, falling back to text chunking",
                                    path.display()
                                );
                            }
                        }
                    }
                    Err(e) => {
                        tracing::debug!(
                            "Failed to create ChunkCode for {}: {}, falling back to text chunking",
                            path.display(),
                            e
                        );
                    }
                }
            } else {
                tracing::debug!(
                    "Skipping AST chunking for {} (content too small or empty)",
                    path.display()
                );
            }
        }

        // Fall back to text chunking for unsupported languages or failed AST setup
        tracing::debug!("Using text chunking for {}", path.display());
        ChunkText::from_max_characters(self.chunk_size)
            .transform_node(node)
            .await
    }

    fn concurrency(&self) -> Option<usize> {
        None
    }
}

impl AdaptiveCodeChunker {
    /// Extract PDF content and create one node per page
    async fn chunk_pdf(&self, node: Node) -> IndexingStream {
        let path = node.path.clone();
        let config = self.pdf_config.clone().unwrap_or_default();
        let extractor = PdfExtractor::new(config);

        // Read the PDF file from disk (FileLoader may have failed to read it properly)
        let pdf_bytes = match tokio::fs::read(&path).await {
            Ok(bytes) => bytes,
            Err(e) => {
                tracing::warn!("Failed to read PDF file {}: {}", path.display(), e);
                return IndexingStream::empty();
            }
        };

        // Extract pages
        let pages = match extractor.extract_text_from_bytes(&pdf_bytes, &path) {
            Ok(pages) => pages,
            Err(e) => {
                tracing::warn!("Failed to extract text from PDF {}: {}", path.display(), e);
                return IndexingStream::empty();
            }
        };

        if pages.is_empty() {
            tracing::debug!("No text content found in PDF: {}", path.display());
            return IndexingStream::empty();
        }

        tracing::debug!(
            "Extracted {} pages from PDF: {}",
            pages.len(),
            path.display()
        );

        // Convert pages to nodes wrapped in Result
        let nodes: Vec<Result<Node, anyhow::Error>> = pages
            .into_iter()
            .map(|page| {
                let mut new_node = Node::new(page.content);
                new_node.path = path.clone();

                // Store PDF-specific metadata
                new_node
                    .metadata
                    .insert("page_number", page.page_number as i64);
                new_node
                    .metadata
                    .insert("total_pages", page.total_pages as i64);
                new_node.metadata.insert("content_type", "docs".to_string());
                new_node.metadata.insert("file_type", "pdf".to_string());

                // For PDFs, use page number as line range (since PDFs are page-based, not line-based)
                // This prevents showing "lines 0-0" in search results
                new_node
                    .metadata
                    .insert("start_line", page.page_number as i64);
                new_node
                    .metadata
                    .insert("end_line", page.page_number as i64);

                // Store image path if available
                if let Some(ref img_path) = page.image_path {
                    new_node.metadata.insert("image_path", img_path.clone());
                }

                Ok(new_node)
            })
            .collect();

        IndexingStream::iter(nodes)
    }
}

/// Metadata extractor that adds refs/defs for supported languages
#[derive(Clone)]
struct MetadataExtractor;

impl MetadataExtractor {
    fn new() -> Self {
        Self
    }

    /// Check if a language has refs/defs extraction support in swiftide-integrations v0.30.1
    /// Code tree refs/defs has unimplemented!() at code_tree.rs:124 for C, C++, Elixir, HTML
    fn has_refs_defs_support(
        lang: &swiftide::integrations::treesitter::SupportedLanguages,
    ) -> bool {
        use swiftide::integrations::treesitter::SupportedLanguages;
        matches!(
            lang,
            SupportedLanguages::Rust
                | SupportedLanguages::Python
                | SupportedLanguages::Javascript
                | SupportedLanguages::Typescript
                | SupportedLanguages::Java
                | SupportedLanguages::Ruby
                | SupportedLanguages::Go
                | SupportedLanguages::Solidity
        )
    }
}

impl WithIndexingDefaults for MetadataExtractor {}

#[async_trait::async_trait]
impl Transformer for MetadataExtractor {
    async fn transform_node(&self, node: Node) -> Result<Node> {
        // Try to extract refs/defs for supported languages
        if let Some(lang) = detect_language(&node.path) {
            // Check if this language supports refs/defs extraction
            if !Self::has_refs_defs_support(&lang) {
                tracing::debug!(
                    "Skipping refs/defs extraction for {} - language {:?} has incomplete support in swiftide v0.30.1",
                    node.path.display(),
                    lang
                );
                return Ok(node);
            }

            match MetadataRefsDefsCode::try_from_language(lang) {
                Ok(extractor) => {
                    // Try extraction, but return node unchanged on error
                    match extractor.transform_node(node.clone()).await {
                        Ok(transformed) => return Ok(transformed),
                        Err(e) => {
                            tracing::warn!(
                                "Refs/defs extraction failed for {}: {}, continuing without metadata",
                                node.path.display(),
                                e
                            );
                            return Ok(node);
                        }
                    }
                }
                Err(e) => {
                    tracing::debug!(
                        "Could not create refs/defs extractor for {}: {}",
                        node.path.display(),
                        e
                    );
                }
            }
        }
        // Return node unchanged if language not supported
        Ok(node)
    }

    fn concurrency(&self) -> Option<usize> {
        None
    }
}

/// Outline extractor that generates code outline for supported languages
#[derive(Clone)]
struct OutlineExtractor {
    min_file_size: usize,
}

impl OutlineExtractor {
    fn new(min_file_size: usize) -> Self {
        Self { min_file_size }
    }

    /// Check if a language has full outliner support in swiftide-integrations v0.30.1
    /// Some languages have unimplemented!() panics in CodeOutliner::is_unneeded_node
    fn has_outliner_support(lang: &swiftide::integrations::treesitter::SupportedLanguages) -> bool {
        use swiftide::integrations::treesitter::SupportedLanguages;
        matches!(
            lang,
            SupportedLanguages::Rust
                | SupportedLanguages::Python
                | SupportedLanguages::Javascript
                | SupportedLanguages::Typescript
                | SupportedLanguages::Java
                | SupportedLanguages::Ruby
        )
    }
}

impl WithIndexingDefaults for OutlineExtractor {}

#[async_trait::async_trait]
impl Transformer for OutlineExtractor {
    async fn transform_node(&self, node: Node) -> Result<Node> {
        // Skip small files
        if node.chunk.len() < self.min_file_size {
            return Ok(node);
        }

        // Try to generate outline for supported languages
        if let Some(lang) = detect_language(&node.path) {
            // Check if this language has full outliner support
            // Skip languages with unimplemented!() to avoid panics
            if !Self::has_outliner_support(&lang) {
                tracing::debug!(
                    "Skipping outline generation for {} - language {:?} has incomplete outliner implementation in swiftide v0.30.1",
                    node.path.display(),
                    lang
                );
                return Ok(node);
            }

            match OutlineCodeTreeSitter::try_for_language(lang, Some(self.min_file_size)) {
                Ok(outliner) => {
                    // Try outline extraction, but return node unchanged on error
                    match outliner.transform_node(node.clone()).await {
                        Ok(transformed) => return Ok(transformed),
                        Err(e) => {
                            tracing::warn!(
                                "Outline extraction failed for {}: {}, continuing without outline",
                                node.path.display(),
                                e
                            );
                            return Ok(node);
                        }
                    }
                }
                Err(e) => {
                    tracing::debug!(
                        "Could not create outline extractor for {}: {}",
                        node.path.display(),
                        e
                    );
                }
            }
        }
        // Return node unchanged if language not supported
        Ok(node)
    }

    fn concurrency(&self) -> Option<usize> {
        None
    }
}

/// Line number extractor that calculates start_line and end_line from byte offset
/// and stores them in the node's metadata for persistence to Qdrant.
#[derive(Clone)]
struct LineNumberExtractor;

impl LineNumberExtractor {
    fn new() -> Self {
        Self
    }

    /// Calculate line number from byte offset by counting newlines
    fn byte_offset_to_line(content: &str, byte_offset: usize) -> u32 {
        let clamped_offset = byte_offset.min(content.len());
        let prefix = &content[..clamped_offset];
        // Line numbers are 1-based
        (prefix.matches('\n').count() + 1) as u32
    }

    /// Calculate end line by counting newlines in the chunk
    fn calculate_end_line(start_line: u32, chunk: &str) -> u32 {
        let newlines_in_chunk = chunk.matches('\n').count();
        start_line + newlines_in_chunk as u32
    }

    /// Find the byte offset of a chunk within the original content.
    /// Returns the offset if found, or 0 if not found.
    /// This handles cases where the chunker doesn't set the offset (e.g., ChunkText).
    fn find_chunk_offset(original: &str, chunk: &str) -> usize {
        // If chunk is empty or too short, can't reliably find it
        if chunk.len() < 10 {
            return 0;
        }

        // Try to find the chunk in the original content
        // Use the first 100 chars as a search key to handle minor whitespace differences
        let search_key: String = chunk.chars().take(100).collect();
        if let Some(offset) = original.find(&search_key) {
            return offset;
        }

        // If exact match fails, try trimmed version
        let trimmed_key = search_key.trim();
        if trimmed_key.len() >= 20 {
            if let Some(offset) = original.find(trimmed_key) {
                return offset;
            }
        }

        0
    }
}

impl WithIndexingDefaults for LineNumberExtractor {}

#[async_trait::async_trait]
impl Transformer for LineNumberExtractor {
    async fn transform_node(&self, mut node: Node) -> Result<Node> {
        // Skip if line numbers are already set (e.g., by PDF chunker which uses page numbers)
        if let Some(start) = node.metadata.get("start_line").and_then(|v| v.as_i64()) {
            if start > 0 {
                // Line numbers already set, don't overwrite
                return Ok(node);
            }
        }

        // Read the original file to calculate line numbers from byte offset
        let file_path = node.path.clone();

        // Try to read the file - if we can't, log and continue without line numbers
        let original_content = match tokio::fs::read_to_string(&file_path).await {
            Ok(content) => content,
            Err(e) => {
                tracing::debug!(
                    "Could not read file {} for line number calculation: {}",
                    file_path.display(),
                    e
                );
                // Set defaults in metadata only if not already set
                if node.metadata.get("start_line").is_none() {
                    node.metadata.insert("start_line", 0i64);
                }
                if node.metadata.get("end_line").is_none() {
                    node.metadata.insert("end_line", 0i64);
                }
                return Ok(node);
            }
        };

        // Use node.offset if set, otherwise try to find the chunk in the file
        let byte_offset = if node.offset > 0 {
            node.offset
        } else {
            Self::find_chunk_offset(&original_content, &node.chunk)
        };

        // Calculate start line from byte offset
        let start_line = Self::byte_offset_to_line(&original_content, byte_offset);

        // Calculate end line based on chunk content
        let end_line = Self::calculate_end_line(start_line, &node.chunk);

        // Store in metadata so it gets persisted to Qdrant
        node.metadata.insert("start_line", start_line as i64);
        node.metadata.insert("end_line", end_line as i64);

        tracing::trace!(
            "Calculated line numbers for {}: {}-{} (offset: {}, computed: {})",
            file_path.display(),
            start_line,
            end_line,
            node.offset,
            byte_offset != node.offset
        );

        Ok(node)
    }

    fn concurrency(&self) -> Option<usize> {
        // Allow parallel processing since we're just reading files
        Some(8)
    }
}

/// Content type classifier transformer that sets content_type metadata
#[derive(Clone)]
struct ContentTypeTransformer {
    classifier: ContentTypeClassifier,
}

impl ContentTypeTransformer {
    fn new() -> Self {
        Self {
            classifier: ContentTypeClassifier::new(),
        }
    }
}

impl WithIndexingDefaults for ContentTypeTransformer {}

#[async_trait::async_trait]
impl Transformer for ContentTypeTransformer {
    async fn transform_node(&self, mut node: Node) -> Result<Node> {
        let content_type = self.classifier.classify(&node.path);
        node.metadata
            .insert("content_type", content_type.as_str().to_string());
        Ok(node)
    }

    fn concurrency(&self) -> Option<usize> {
        Some(16) // Pure CPU work, can be highly parallel
    }
}

/// Symbol scope extractor that identifies the containing function/class for code chunks
#[derive(Clone)]
struct SymbolScopeExtractor;

impl SymbolScopeExtractor {
    fn new() -> Self {
        Self
    }

    /// Extract containing scope from chunk content based on file extension
    fn extract_scope(&self, content: &str, path: &Path) -> Option<(String, String)> {
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");

        match extension {
            "rs" => self.extract_rust_scope(content),
            "py" => self.extract_python_scope(content),
            "ts" | "tsx" | "js" | "jsx" => self.extract_typescript_scope(content),
            "go" => self.extract_go_scope(content),
            "java" => self.extract_java_scope(content),
            _ => None,
        }
    }

    fn extract_rust_scope(&self, content: &str) -> Option<(String, String)> {
        // Look for function/method/struct/impl definitions at the start of lines
        for line in content.lines() {
            let trimmed = line.trim();

            // impl Type or impl Trait for Type
            if trimmed.starts_with("impl ") || trimmed.starts_with("impl<") {
                let rest = trimmed.strip_prefix("impl").unwrap_or(trimmed);
                let rest = rest.trim_start_matches(|c: char| c == '<' || c.is_whitespace());
                // Skip generic parameters
                let rest = if rest.starts_with('<') {
                    if let Some(end) = Self::find_matching_bracket(rest, '<', '>') {
                        rest[end + 1..].trim()
                    } else {
                        rest
                    }
                } else {
                    rest
                };

                if let Some(for_idx) = rest.find(" for ") {
                    let trait_name = Self::extract_identifier(rest);
                    let type_part = &rest[for_idx + 5..];
                    let type_name = Self::extract_identifier(type_part.trim());
                    return Some((
                        format!("{} for {}", trait_name, type_name),
                        "impl".to_string(),
                    ));
                } else {
                    let name = Self::extract_identifier(rest);
                    if !name.is_empty() {
                        return Some((format!("impl {}", name), "impl".to_string()));
                    }
                }
            }

            // pub fn name or fn name or async fn name
            if let Some(idx) = trimmed.find("fn ") {
                let rest = &trimmed[idx + 3..];
                let name = Self::extract_identifier(rest);
                if !name.is_empty() {
                    return Some((name, "function".to_string()));
                }
            }

            // struct Name
            if trimmed.contains("struct ") {
                if let Some(idx) = trimmed.find("struct ") {
                    let rest = &trimmed[idx + 7..];
                    let name = Self::extract_identifier(rest);
                    if !name.is_empty() {
                        return Some((name, "struct".to_string()));
                    }
                }
            }

            // trait Name
            if trimmed.contains("trait ") {
                if let Some(idx) = trimmed.find("trait ") {
                    let rest = &trimmed[idx + 6..];
                    let name = Self::extract_identifier(rest);
                    if !name.is_empty() {
                        return Some((name, "trait".to_string()));
                    }
                }
            }

            // mod name
            if trimmed.starts_with("mod ") || trimmed.starts_with("pub mod ") {
                let idx = trimmed.find("mod ").unwrap();
                let rest = &trimmed[idx + 4..];
                let name = Self::extract_identifier(rest);
                if !name.is_empty() {
                    return Some((name, "module".to_string()));
                }
            }
        }
        None
    }

    fn extract_python_scope(&self, content: &str) -> Option<(String, String)> {
        for line in content.lines() {
            let trimmed = line.trim();

            // class ClassName
            if let Some(rest) = trimmed.strip_prefix("class ") {
                let name_end = rest.find(['(', ':']).unwrap_or(rest.len());
                let name = rest[..name_end].trim();
                if !name.is_empty() {
                    return Some((name.to_string(), "class".to_string()));
                }
            }

            // def function_name or async def function_name
            let fn_start = if trimmed.starts_with("async def ") {
                Some(10)
            } else if trimmed.starts_with("def ") {
                Some(4)
            } else {
                None
            };

            if let Some(start) = fn_start {
                let rest = &trimmed[start..];
                if let Some(paren_idx) = rest.find('(') {
                    let name = rest[..paren_idx].trim();
                    if !name.is_empty() {
                        return Some((name.to_string(), "function".to_string()));
                    }
                }
            }
        }
        None
    }

    fn extract_typescript_scope(&self, content: &str) -> Option<(String, String)> {
        for line in content.lines() {
            let trimmed = line.trim();

            // Remove export prefix if present
            let trimmed = trimmed.strip_prefix("export ").unwrap_or(trimmed);

            // class ClassName
            if let Some(rest) = trimmed.strip_prefix("class ") {
                let name = Self::extract_identifier(rest);
                if !name.is_empty() {
                    return Some((name, "class".to_string()));
                }
            }

            // interface InterfaceName
            if let Some(rest) = trimmed.strip_prefix("interface ") {
                let name = Self::extract_identifier(rest);
                if !name.is_empty() {
                    return Some((name, "interface".to_string()));
                }
            }

            // function name or async function name
            let fn_start = if trimmed.starts_with("async function ") {
                Some(15)
            } else if trimmed.starts_with("function ") {
                Some(9)
            } else {
                None
            };

            if let Some(start) = fn_start {
                let rest = &trimmed[start..];
                if let Some(paren_idx) = rest.find('(') {
                    let name = rest[..paren_idx].trim();
                    if !name.is_empty() {
                        return Some((name.to_string(), "function".to_string()));
                    }
                }
            }

            // const name = ... (arrow function)
            if trimmed.starts_with("const ") && trimmed.contains("=>") {
                let rest = &trimmed[6..];
                if let Some(eq_idx) = rest.find('=') {
                    let name = rest[..eq_idx].trim();
                    if !name.is_empty() {
                        return Some((name.to_string(), "function".to_string()));
                    }
                }
            }
        }
        None
    }

    fn extract_go_scope(&self, content: &str) -> Option<(String, String)> {
        for line in content.lines() {
            let trimmed = line.trim();

            // func Name or func (r *Receiver) Name
            if let Some(rest) = trimmed.strip_prefix("func ") {
                // Method with receiver
                if rest.starts_with('(') {
                    if let Some(paren_end) = rest.find(')') {
                        let after_receiver = rest[paren_end + 1..].trim();
                        if let Some(paren_idx) = after_receiver.find('(') {
                            let name = after_receiver[..paren_idx].trim();
                            if !name.is_empty() {
                                return Some((name.to_string(), "method".to_string()));
                            }
                        }
                    }
                } else {
                    // Regular function
                    if let Some(paren_idx) = rest.find('(') {
                        let name = rest[..paren_idx].trim();
                        if !name.is_empty() {
                            return Some((name.to_string(), "function".to_string()));
                        }
                    }
                }
            }

            // type Name struct/interface
            if let Some(rest) = trimmed.strip_prefix("type ") {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                if parts.len() >= 2 {
                    let name = parts[0];
                    let kind = match parts[1] {
                        "struct" => "struct",
                        "interface" => "interface",
                        _ => "type",
                    };
                    return Some((name.to_string(), kind.to_string()));
                }
            }
        }
        None
    }

    fn extract_java_scope(&self, content: &str) -> Option<(String, String)> {
        for line in content.lines() {
            let trimmed = line.trim();

            // Remove visibility and modifiers
            let trimmed = trimmed
                .strip_prefix("public ")
                .or_else(|| trimmed.strip_prefix("private "))
                .or_else(|| trimmed.strip_prefix("protected "))
                .unwrap_or(trimmed);
            let trimmed = trimmed
                .strip_prefix("static ")
                .or_else(|| trimmed.strip_prefix("final "))
                .or_else(|| trimmed.strip_prefix("abstract "))
                .unwrap_or(trimmed);

            // class ClassName
            if let Some(rest) = trimmed.strip_prefix("class ") {
                let name = Self::extract_identifier(rest);
                if !name.is_empty() {
                    return Some((name, "class".to_string()));
                }
            }

            // interface InterfaceName
            if let Some(rest) = trimmed.strip_prefix("interface ") {
                let name = Self::extract_identifier(rest);
                if !name.is_empty() {
                    return Some((name, "interface".to_string()));
                }
            }

            // Method: looks like "ReturnType methodName("
            if trimmed.contains('(')
                && !trimmed.starts_with("if ")
                && !trimmed.starts_with("for ")
                && !trimmed.starts_with("while ")
                && !trimmed.contains("new ")
            {
                if let Some(paren_idx) = trimmed.find('(') {
                    let before_paren = &trimmed[..paren_idx];
                    let parts: Vec<&str> = before_paren.split_whitespace().collect();
                    if parts.len() >= 2 {
                        let name = parts.last().unwrap();
                        // Skip constructors (capitalized names)
                        if !name
                            .chars()
                            .next()
                            .map(|c| c.is_uppercase())
                            .unwrap_or(true)
                        {
                            return Some((name.to_string(), "method".to_string()));
                        }
                    }
                }
            }
        }
        None
    }

    fn extract_identifier(text: &str) -> String {
        text.chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect()
    }

    fn find_matching_bracket(text: &str, open: char, close: char) -> Option<usize> {
        let mut depth = 0;
        for (i, c) in text.char_indices() {
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
        None
    }
}

impl WithIndexingDefaults for SymbolScopeExtractor {}

#[async_trait::async_trait]
impl Transformer for SymbolScopeExtractor {
    async fn transform_node(&self, mut node: Node) -> Result<Node> {
        // Only extract scope for code content types
        let content_type = node
            .metadata
            .get("content_type")
            .and_then(|v| v.as_str())
            .unwrap_or("code");

        if content_type != "code" && content_type != "test" {
            return Ok(node);
        }

        if let Some((scope_name, scope_kind)) = self.extract_scope(&node.chunk, &node.path) {
            node.metadata.insert("symbol_scope", scope_name);
            node.metadata.insert("scope_kind", scope_kind);
        }

        Ok(node)
    }

    fn concurrency(&self) -> Option<usize> {
        Some(16) // Pure CPU work, can be highly parallel
    }
}
