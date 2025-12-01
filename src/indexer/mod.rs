mod discovery;
pub mod language_detection;
mod pipeline;
mod swiftide_pipeline;
mod watcher;

pub use discovery::FileDiscovery;
pub use pipeline::IndexingPipeline;
pub use swiftide_pipeline::SwiftidePipeline;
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
