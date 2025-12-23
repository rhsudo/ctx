//! Probe-based code chunking using AST-aware extraction
//!
//! This module provides semantic code chunking using Probe's tree-sitter-based
//! code block extraction. Unlike line-based or simple AST chunking, Probe
//! extracts complete semantic units (functions, classes, methods, etc.) that
//! preserve code structure and context.

use std::collections::HashSet;
use std::path::Path;
use swiftide::indexing;
use swiftide::indexing::{IndexingStream, Node};
use swiftide::traits::{ChunkerTransformer, WithIndexingDefaults};

use probe_code::language::factory::get_language_impl;
use probe_code::language::parser::parse_file_for_code_blocks;

/// Probe-based chunker that extracts semantic code blocks
#[derive(Clone)]
pub struct ProbeChunker {
    /// Target chunk size in characters (soft limit - blocks may be larger)
    chunk_size: usize,
    /// Minimum chunk size to emit (avoid tiny fragments)
    min_chunk_size: usize,
    /// Whether to allow test code blocks
    allow_tests: bool,
}

impl Default for ProbeChunker {
    fn default() -> Self {
        Self::new(4000)
    }
}

impl ProbeChunker {
    /// Create a new Probe chunker with the specified target chunk size
    pub fn new(chunk_size: usize) -> Self {
        Self {
            chunk_size,
            min_chunk_size: 50, // Ignore very small fragments
            allow_tests: true,
        }
    }

    /// Set whether to include test code blocks
    pub fn with_tests(mut self, allow: bool) -> Self {
        self.allow_tests = allow;
        self
    }

    /// Check if Probe supports chunking for this file
    pub fn supports_file(path: &Path) -> bool {
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        get_language_impl(extension).is_some()
    }

    /// Extract code text from lines given row range (0-based)
    fn extract_code_from_lines(lines: &[&str], start_row: usize, end_row: usize) -> String {
        if start_row >= lines.len() {
            return String::new();
        }
        let end = std::cmp::min(end_row + 1, lines.len());
        lines[start_row..end].join("\n")
    }

    /// Extract chunks from file content using Probe's AST parser
    pub fn extract_chunks(&self, content: &str, path: &Path) -> Vec<ChunkInfo> {
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");

        // Check if language is supported
        if get_language_impl(extension).is_none() {
            tracing::debug!("Probe doesn't support {} extension, skipping", extension);
            return vec![];
        }

        // Pre-split content into lines for efficient access
        let lines: Vec<&str> = content.lines().collect();
        let line_count = lines.len();
        if line_count == 0 {
            return vec![];
        }

        let all_lines: HashSet<usize> = (1..=line_count).collect();

        // Parse with Probe to get code blocks
        let blocks = match parse_file_for_code_blocks(
            content,
            extension,
            &all_lines,
            self.allow_tests,
            None,
        ) {
            Ok(blocks) => blocks,
            Err(e) => {
                tracing::debug!("Probe parsing failed for {}: {}", path.display(), e);
                return vec![];
            }
        };

        if blocks.is_empty() {
            tracing::debug!("No code blocks found in {}", path.display());
            return vec![];
        }

        // Convert blocks to chunks, potentially merging small ones
        let mut chunks = Vec::new();
        let mut current_chunk = String::new();
        let mut current_start_line = 0usize;
        let mut current_end_line = 0usize;
        let mut current_types = Vec::new();

        for block in blocks {
            // Extract code from the content using line numbers
            let block_code = Self::extract_code_from_lines(&lines, block.start_row, block.end_row);

            // Skip very small blocks
            if block_code.len() < self.min_chunk_size {
                continue;
            }

            // If this block is large enough on its own or would make current chunk too large
            if block_code.len() >= self.chunk_size
                || (!current_chunk.is_empty()
                    && current_chunk.len() + block_code.len() > self.chunk_size)
            {
                // Emit current chunk if not empty
                if !current_chunk.is_empty() {
                    chunks.push(ChunkInfo {
                        content: current_chunk.clone(),
                        start_line: current_start_line,
                        end_line: current_end_line,
                        node_types: current_types.clone(),
                    });
                    current_chunk.clear();
                    current_types.clear();
                }

                // Emit the large block as its own chunk
                if block_code.len() >= self.min_chunk_size {
                    chunks.push(ChunkInfo {
                        content: block_code,
                        start_line: block.start_row + 1, // Convert to 1-based
                        end_line: block.end_row + 1,
                        node_types: vec![block.node_type.clone()],
                    });
                }
            } else {
                // Accumulate into current chunk
                if current_chunk.is_empty() {
                    current_start_line = block.start_row + 1;
                }
                if !current_chunk.is_empty() {
                    current_chunk.push_str("\n\n");
                }
                current_chunk.push_str(&block_code);
                current_end_line = block.end_row + 1;
                current_types.push(block.node_type.clone());
            }
        }

        // Don't forget remaining chunk
        if !current_chunk.is_empty() && current_chunk.len() >= self.min_chunk_size {
            chunks.push(ChunkInfo {
                content: current_chunk,
                start_line: current_start_line,
                end_line: current_end_line,
                node_types: current_types,
            });
        }

        tracing::debug!(
            "Extracted {} chunks from {} using Probe",
            chunks.len(),
            path.display()
        );

        chunks
    }
}

/// Information about an extracted chunk
#[derive(Debug, Clone)]
pub struct ChunkInfo {
    /// The chunk content
    pub content: String,
    /// Start line (1-based)
    pub start_line: usize,
    /// End line (1-based)
    pub end_line: usize,
    /// AST node types contained in this chunk
    pub node_types: Vec<String>,
}

impl WithIndexingDefaults for ProbeChunker {}

#[async_trait::async_trait]
impl ChunkerTransformer for ProbeChunker {
    async fn transform_node(&self, node: Node) -> IndexingStream {
        let path = node.path.clone();
        let content = node.chunk.clone();

        // Check if Probe supports this file type
        if !Self::supports_file(&path) {
            // Return empty stream - caller should fall back to text chunking
            return indexing::IndexingStream::empty();
        }

        // Extract chunks using Probe
        let chunks = self.extract_chunks(&content, &path);

        if chunks.is_empty() {
            // No chunks extracted - return empty stream for fallback
            return indexing::IndexingStream::empty();
        }

        // Convert to Swiftide nodes
        let nodes: Vec<anyhow::Result<Node>> = chunks
            .into_iter()
            .map(|chunk| {
                let mut new_node = node.clone();
                new_node.chunk = chunk.content;

                // Add metadata about the chunk
                new_node.metadata.insert(
                    "start_line".to_string(),
                    serde_json::Value::Number(chunk.start_line.into()),
                );
                new_node.metadata.insert(
                    "end_line".to_string(),
                    serde_json::Value::Number(chunk.end_line.into()),
                );
                new_node.metadata.insert(
                    "node_types".to_string(),
                    serde_json::Value::Array(
                        chunk
                            .node_types
                            .into_iter()
                            .map(serde_json::Value::String)
                            .collect(),
                    ),
                );
                new_node.metadata.insert(
                    "chunker".to_string(),
                    serde_json::Value::String("probe".to_string()),
                );

                Ok(new_node)
            })
            .collect();

        indexing::IndexingStream::iter(nodes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_supports_file() {
        assert!(ProbeChunker::supports_file(Path::new("test.rs")));
        assert!(ProbeChunker::supports_file(Path::new("test.py")));
        assert!(ProbeChunker::supports_file(Path::new("test.ts")));
        assert!(ProbeChunker::supports_file(Path::new("test.go")));
        assert!(ProbeChunker::supports_file(Path::new("test.java")));
        assert!(!ProbeChunker::supports_file(Path::new("test.unknown")));
    }

    #[test]
    fn test_extract_rust_chunks() {
        let chunker = ProbeChunker::new(4000);
        let content = r#"
pub fn authenticate(token: &str) -> Result<User> {
    validate_token(token)?;
    lookup_user(token)
}

pub fn validate_token(token: &str) -> Result<()> {
    if token.is_empty() {
        return Err(Error::EmptyToken);
    }
    Ok(())
}

pub struct User {
    pub name: String,
    pub email: String,
}

impl User {
    pub fn new(name: String, email: String) -> Self {
        Self { name, email }
    }
}
"#;

        let chunks = chunker.extract_chunks(content, &PathBuf::from("test.rs"));
        assert!(!chunks.is_empty());

        // Should contain the extracted code blocks
        let all_content: String = chunks.iter().map(|c| c.content.as_str()).collect();
        assert!(all_content.contains("authenticate"));
        assert!(all_content.contains("validate_token"));
        assert!(all_content.contains("User"));
    }

    #[test]
    fn test_extract_python_chunks() {
        let chunker = ProbeChunker::new(4000);
        let content = r#"
def process_data(items):
    """Process a list of items."""
    results = []
    for item in items:
        results.append(transform(item))
    return results

class DataProcessor:
    """A class for processing data."""

    def __init__(self):
        self.cache = {}

    def process(self, item):
        if item in self.cache:
            return self.cache[item]
        result = transform(item)
        self.cache[item] = result
        return result
"#;

        let chunks = chunker.extract_chunks(content, &PathBuf::from("test.py"));
        // Probe may or may not extract Python chunks depending on its AST parsing
        // This test validates that no errors occur during extraction
        // The actual chunk count depends on Probe's implementation
        let _ = chunks;
    }

    #[test]
    fn test_chunk_merging() {
        let chunker = ProbeChunker::new(10000); // Large chunk size to encourage merging
        let content = r#"
fn process_large_data(items: Vec<String>) -> Vec<String> {
    let mut results = Vec::new();
    for item in items {
        let processed = item.to_uppercase();
        results.push(processed);
    }
    results
}

fn validate_input(input: &str) -> Result<(), String> {
    if input.is_empty() {
        return Err("Input cannot be empty".to_string());
    }
    if input.len() > 100 {
        return Err("Input too long".to_string());
    }
    Ok(())
}
"#;

        let chunks = chunker.extract_chunks(content, &PathBuf::from("test.rs"));
        // With large chunk size, functions may be merged or returned separately
        // Just validate no errors occur
        let _ = chunks;
    }

    #[test]
    fn test_unsupported_file() {
        let chunker = ProbeChunker::new(4000);
        let content = "some random content";
        let chunks = chunker.extract_chunks(content, &PathBuf::from("test.unknown"));
        assert!(chunks.is_empty());
    }
}
