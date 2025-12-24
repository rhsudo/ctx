pub mod content_type;
mod discovery;
pub mod index_state;
pub mod language_detection;
pub mod pdf;
mod pipeline;
pub mod probe_chunker;
pub mod progress;
mod swiftide_pipeline;
#[cfg(feature = "symbols")]
pub mod symbol_storage;
pub mod test_detection;
mod watcher;

pub use content_type::{ContentType, ContentTypeClassifier};
pub use discovery::FileDiscovery;
pub use index_state::{
    compute_file_hash, compute_file_hashes_parallel, FileState, IndexState, IndexStateStorage,
    JsonFileStorage,
};
pub use pdf::{PdfExtractionConfig, PdfExtractor, PdfPageChunk};
pub use pipeline::IndexingPipeline;
pub use probe_chunker::{ChunkInfo, ProbeChunker};
pub use progress::{IndexingProgress, ProgressConfig};
pub use swiftide_pipeline::SwiftidePipeline;
#[cfg(feature = "symbols")]
pub use symbol_storage::{SymbolCollector, SymbolStorageTransformer};
pub use test_detection::{is_test_file, is_test_file_str};
pub use watcher::{FileWatcher, WatchEvent};

use serde::{Deserialize, Serialize};

/// Metadata for an indexed chunk
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkMetadata {
    pub file_path: String,
    pub content: String,
    pub start_line: u32,
    pub end_line: u32,
    pub language: Option<String>,
    /// Content type classification (code, test, docs, config, generated, data)
    pub content_type: Option<String>,
    /// Containing symbol scope (e.g., function/class name)
    pub symbol_scope: Option<String>,
    /// Kind of the containing scope (function, method, class, struct, impl, module)
    pub scope_kind: Option<String>,
}

/// Summary of indexing results
#[derive(Debug, Clone)]
pub struct IndexingSummary {
    pub files_processed: u64,
    pub chunks_created: u64,
    pub symbols_extracted: u64,
    pub errors: Vec<String>,
    pub duration_secs: f64,
}
