//! Documentation indexing pipeline
//!
//! Provides Swiftide-based indexing optimized for documentation content:
//! - Larger chunks (2000-4000 chars) with markdown-aware splitting
//! - Header hierarchy extraction as metadata
//! - Documentation-specific collection naming

use anyhow::Result;
use async_openai::config::OpenAIConfig;
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use swiftide::indexing;
use swiftide::indexing::transformers::{Embed, SparseEmbed};
use swiftide::indexing::{EmbeddedField, IndexingStream, Node};
use swiftide::integrations::fastembed::FastEmbed;
use swiftide::integrations::openai::OpenAI;
use swiftide::integrations::qdrant::Qdrant;
use swiftide::traits::{ChunkerTransformer, EmbeddingModel, Transformer, WithIndexingDefaults};

use ctx_core::config::{Config, EmbeddingProvider};

use super::models::DocPage;

/// Summary of indexing operation
#[derive(Debug, Clone)]
pub struct DocsIndexingSummary {
    pub pages_processed: u64,
    pub chunks_created: u64,
    pub errors: Vec<String>,
    pub duration_secs: f64,
}

/// Documentation indexing pipeline using Swiftide
pub struct DocsIndexingPipeline {
    config: Config,
}

impl DocsIndexingPipeline {
    pub fn new(config: Config) -> Self {
        Self { config }
    }

    /// Index a collection of documentation pages
    pub async fn index(
        &self,
        pages: Vec<DocPage>,
        collection_name: &str,
        force: bool,
    ) -> Result<DocsIndexingSummary> {
        let start = Instant::now();

        if pages.is_empty() {
            return Ok(DocsIndexingSummary {
                pages_processed: 0,
                chunks_created: 0,
                errors: vec!["No pages to index".to_string()],
                duration_secs: start.elapsed().as_secs_f64(),
            });
        }

        let full_collection_name =
            format!("{}_{}", self.config.docs.collection_prefix, collection_name);

        if force {
            self.delete_collection_if_exists(&full_collection_name)
                .await?;
        }

        let qdrant = self.build_qdrant_storage(&full_collection_name)?;

        let chunks_created = Arc::new(AtomicU64::new(0));
        let chunks_counter = chunks_created.clone();
        let errors: Arc<std::sync::Mutex<Vec<String>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let errors_clone = errors.clone();

        let pages_count = pages.len() as u64;

        let result = match self.config.embedding.provider {
            EmbeddingProvider::OpenAI => {
                self.run_openai_pipeline(pages, qdrant, chunks_counter, errors_clone)
                    .await
            }
            EmbeddingProvider::FastEmbed => {
                self.run_fastembed_pipeline(pages, qdrant, chunks_counter, errors_clone)
                    .await
            }
        };

        if let Err(e) = result {
            let mut errs = errors.lock().unwrap();
            errs.push(format!("Pipeline error: {}", e));
        }

        let final_errors = errors.lock().unwrap().clone();

        Ok(DocsIndexingSummary {
            pages_processed: pages_count,
            chunks_created: chunks_created.load(Ordering::Relaxed),
            errors: final_errors,
            duration_secs: start.elapsed().as_secs_f64(),
        })
    }

    async fn delete_collection_if_exists(&self, collection_name: &str) -> Result<()> {
        let qdrant_client = qdrant_client::Qdrant::from_url(&self.config.qdrant.url).build()?;
        let collections = qdrant_client.list_collections().await?;
        let exists = collections
            .collections
            .iter()
            .any(|c| c.name == collection_name);
        if exists {
            tracing::info!("Deleting existing collection: {}", collection_name);
            qdrant_client.delete_collection(collection_name).await?;
        }
        Ok(())
    }

    fn build_qdrant_storage(&self, collection_name: &str) -> Result<Qdrant> {
        let mut builder = Qdrant::builder()
            .vector_size(self.config.embedding.vector_size)
            .collection_name(collection_name);

        if self.config.indexing.advanced.sparse_embeddings {
            builder = builder.with_sparse_vector(EmbeddedField::Combined);
            tracing::info!("Sparse embeddings enabled for docs hybrid search");
        }

        builder.build()
    }

    async fn run_openai_pipeline(
        &self,
        pages: Vec<DocPage>,
        qdrant: Qdrant,
        chunks_counter: Arc<AtomicU64>,
        _errors: Arc<std::sync::Mutex<Vec<String>>>,
    ) -> Result<()> {
        let mut openai_config = OpenAIConfig::new();

        if let Some(ref api_base) = self.config.embedding.api_base {
            openai_config = openai_config.with_api_base(api_base);
            tracing::info!("Using custom embedding endpoint: {}", api_base);
        }

        if let Some(ref api_key) = self.config.embedding.api_key {
            openai_config = openai_config.with_api_key(api_key);
        }

        let openai = OpenAI::builder()
            .client(async_openai::Client::with_config(openai_config))
            .default_embed_model(&self.config.embedding.model)
            .build()?;

        self.run_pipeline_with_embedder(pages, qdrant, chunks_counter, openai, None)
            .await
    }

    async fn run_fastembed_pipeline(
        &self,
        pages: Vec<DocPage>,
        qdrant: Qdrant,
        chunks_counter: Arc<AtomicU64>,
        _errors: Arc<std::sync::Mutex<Vec<String>>>,
    ) -> Result<()> {
        let fastembed = FastEmbed::builder().build()?;

        let sparse_fastembed = if self.config.indexing.advanced.sparse_embeddings {
            Some(FastEmbed::try_default_sparse()?)
        } else {
            None
        };

        self.run_pipeline_with_embedder(pages, qdrant, chunks_counter, fastembed, sparse_fastembed)
            .await
    }

    async fn run_pipeline_with_embedder<E: EmbeddingModel + Clone + 'static>(
        &self,
        pages: Vec<DocPage>,
        qdrant: Qdrant,
        chunks_counter: Arc<AtomicU64>,
        embedder: E,
        sparse_embedder: Option<FastEmbed>,
    ) -> Result<()> {
        let docs_config = self.config.docs.clone();

        tracing::info!(
            "Documentation indexing: chunk_size={}, chunk_overlap={}",
            docs_config.chunk_size,
            docs_config.chunk_overlap
        );

        // Convert pages to nodes
        let nodes: Vec<Node> = pages
            .into_iter()
            .map(|page| {
                let mut node = Node::new(page.content.clone());

                node.metadata
                    .insert("source".to_string(), Value::String(page.source));

                if let Some(title) = page.title {
                    node.metadata
                        .insert("title".to_string(), Value::String(title));
                }

                if !page.headers.is_empty() {
                    node.metadata.insert(
                        "headers".to_string(),
                        Value::String(page.headers.join(" > ")),
                    );
                }

                if let Some(library_name) = page.metadata.library_name {
                    node.metadata
                        .insert("library_name".to_string(), Value::String(library_name));
                }

                if let Some(version) = page.metadata.version {
                    node.metadata
                        .insert("version".to_string(), Value::String(version));
                }

                if let Some(section) = page.metadata.section {
                    node.metadata
                        .insert("section".to_string(), Value::String(section));
                }

                node
            })
            .collect::<Vec<_>>();

        let nodes: Vec<Result<Node>> = nodes.into_iter().map(Ok).collect();
        let stream = IndexingStream::iter(nodes);
        let pipeline = indexing::Pipeline::from_stream(stream);

        // Use markdown-aware chunking
        let pipeline = pipeline.then_chunk(MarkdownChunker::new(
            docs_config.chunk_size,
            docs_config.chunk_overlap,
        ));

        let pipeline = pipeline.log_errors().filter_errors();

        let pipeline = pipeline.then(move |node| {
            chunks_counter.fetch_add(1, Ordering::Relaxed);
            Ok(node)
        });

        // Extract header hierarchy as metadata
        let pipeline = pipeline.then(HeaderHierarchyExtractor::new());

        let pipeline = pipeline.then_in_batch(Embed::new(embedder));

        let pipeline = if let Some(sparse) = sparse_embedder {
            pipeline.then_in_batch(SparseEmbed::new(sparse))
        } else {
            pipeline
        };

        pipeline.then_store_with(qdrant).run().await?;

        Ok(())
    }
}

/// Markdown-aware chunker that respects document structure
#[derive(Clone)]
struct MarkdownChunker {
    chunk_size: usize,
    overlap: usize,
}

impl MarkdownChunker {
    fn new(chunk_size: usize, overlap: usize) -> Self {
        Self {
            chunk_size,
            overlap,
        }
    }
}

#[async_trait::async_trait]
impl ChunkerTransformer for MarkdownChunker {
    async fn transform_node(&self, node: Node) -> IndexingStream {
        let content = &node.chunk;

        // Split at markdown boundaries
        let chunks = split_markdown_aware(content, self.chunk_size, self.overlap);

        if chunks.is_empty() {
            return IndexingStream::empty();
        }

        let nodes: Vec<Result<Node>> = chunks
            .into_iter()
            .map(|chunk| {
                let mut new_node = node.clone();
                new_node.chunk = chunk;
                Ok(new_node)
            })
            .collect();

        IndexingStream::iter(nodes)
    }

    fn concurrency(&self) -> Option<usize> {
        None
    }
}

/// Split markdown content while preserving structure
fn split_markdown_aware(content: &str, target_size: usize, overlap: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let lines: Vec<&str> = content.lines().collect();

    if lines.is_empty() {
        return chunks;
    }

    let mut current_chunk = String::new();
    let mut current_headers: Vec<String> = Vec::new();

    for line in lines {
        let is_header = line.trim_start().starts_with('#');

        // Track header hierarchy
        if is_header {
            let level = line.trim_start().chars().take_while(|&c| c == '#').count();
            // Truncate headers to current level
            current_headers.truncate(level.saturating_sub(1));
            current_headers.push(line.to_string());
        }

        // Check if adding this line would exceed chunk size
        let line_with_newline = format!("{}\n", line);
        if current_chunk.len() + line_with_newline.len() > target_size && !current_chunk.is_empty()
        {
            // Start a new chunk
            chunks.push(current_chunk.trim().to_string());

            // Calculate overlap content
            let overlap_start = if overlap > 0 && !current_headers.is_empty() {
                // Include current header hierarchy as context
                current_headers.join("\n") + "\n\n"
            } else {
                String::new()
            };

            current_chunk = overlap_start;
        }

        current_chunk.push_str(&line_with_newline);
    }

    // Add the last chunk
    if !current_chunk.trim().is_empty() {
        chunks.push(current_chunk.trim().to_string());
    }

    chunks
}

/// Transformer that extracts header hierarchy from chunk content
#[derive(Clone)]
struct HeaderHierarchyExtractor;

impl HeaderHierarchyExtractor {
    fn new() -> Self {
        Self
    }
}

impl WithIndexingDefaults for HeaderHierarchyExtractor {}

#[async_trait::async_trait]
impl Transformer for HeaderHierarchyExtractor {
    async fn transform_node(&self, mut node: Node) -> Result<Node> {
        let headers = extract_headers_from_content(&node.chunk);

        if !headers.is_empty() {
            // Store as breadcrumb-style path
            node.metadata.insert(
                "header_hierarchy".to_string(),
                Value::String(headers.join(" > ")),
            );

            // Store the deepest header as current section
            if let Some(current) = headers.last() {
                node.metadata.insert(
                    "current_section".to_string(),
                    Value::String(current.clone()),
                );
            }
        }

        Ok(node)
    }

    fn concurrency(&self) -> Option<usize> {
        None
    }
}

/// Extract header hierarchy from markdown content
fn extract_headers_from_content(content: &str) -> Vec<String> {
    let mut headers = Vec::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            let header_text = trimmed.trim_start_matches('#').trim();
            if !header_text.is_empty() {
                headers.push(header_text.to_string());
            }
        }
    }

    headers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_split_markdown_aware() {
        let content = r#"# Title

Introduction paragraph.

## Section One

Content for section one that is fairly long.

## Section Two

Content for section two.
"#;

        let chunks = split_markdown_aware(content, 100, 50);

        assert!(!chunks.is_empty());
        // First chunk should start with title
        assert!(chunks[0].starts_with("# Title"));
    }

    #[test]
    fn test_extract_headers_from_content() {
        let content = r#"
# Main Title

Some content.

## Subsection

More content.

### Deep Section
"#;

        let headers = extract_headers_from_content(content);
        assert_eq!(headers.len(), 3);
        assert_eq!(headers[0], "Main Title");
        assert_eq!(headers[1], "Subsection");
        assert_eq!(headers[2], "Deep Section");
    }

    #[test]
    fn test_small_content_single_chunk() {
        let content = "# Small\n\nJust a tiny doc.";
        let chunks = split_markdown_aware(content, 1000, 100);
        assert_eq!(chunks.len(), 1);
    }
}
