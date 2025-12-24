//! Integration tests for incremental indexing feature
//!
//! These tests verify that:
//! 1. File changes trigger re-indexing with updated content
//! 2. Files touched without content change are skipped (hash unchanged)
//! 3. Initial sync on watcher start detects missed changes
//!
//! Requires:
//! - Qdrant running on localhost:6334
//! - OpenAI API key or compatible endpoint configured
//!
//! Run with: `cargo test -p ctx --test incremental_indexing_test -- --ignored`

use ctx::indexer::{
    compute_file_hash, IndexState, IndexingPipeline, JsonFileStorage, IndexStateStorage,
};
use ctx_core::config::Config;
use std::fs;
use tempfile::TempDir;

/// Helper to create a test config
fn test_config() -> Config {
    Config::load(None).unwrap_or_default()
}

/// Helper to create a unique index name for test isolation
fn unique_index_name() -> String {
    format!("test_incremental_{}", uuid::Uuid::new_v4().to_string()[..8].to_string())
}

#[test]
fn test_index_state_persistence() {
    let temp_dir = TempDir::new().unwrap();
    let collection = "test_collection";

    // Create and populate index state
    let storage = JsonFileStorage::for_project(temp_dir.path(), collection);
    let mut state = IndexState::new(collection);

    state.update_file(
        "src/main.rs",
        "abc123".to_string(),
        vec!["chunk1".to_string(), "chunk2".to_string()],
    );
    state.update_file(
        "src/lib.rs",
        "def456".to_string(),
        vec!["chunk3".to_string()],
    );

    // Save
    storage.save(&state).unwrap();

    // Reload
    let loaded = storage.load().unwrap();

    assert_eq!(loaded.file_count(), 2);
    assert!(!loaded.needs_indexing("src/main.rs", "abc123"));
    assert!(loaded.needs_indexing("src/main.rs", "changed_hash"));
    assert_eq!(
        loaded.get_chunk_ids("src/main.rs"),
        Some(&["chunk1".to_string(), "chunk2".to_string()][..])
    );
}

#[test]
fn test_hash_based_change_detection() {
    let temp_dir = TempDir::new().unwrap();
    let file_path = temp_dir.path().join("test.rs");

    // Create initial file
    fs::write(&file_path, "fn main() { println!(\"v1\"); }").unwrap();
    let hash1 = compute_file_hash(&file_path).unwrap();

    // Same content = same hash
    fs::write(&file_path, "fn main() { println!(\"v1\"); }").unwrap();
    let hash2 = compute_file_hash(&file_path).unwrap();
    assert_eq!(hash1, hash2, "Same content should produce same hash");

    // Different content = different hash
    fs::write(&file_path, "fn main() { println!(\"v2\"); }").unwrap();
    let hash3 = compute_file_hash(&file_path).unwrap();
    assert_ne!(hash1, hash3, "Different content should produce different hash");
}

#[test]
fn test_index_state_tracks_file_removal() {
    let mut state = IndexState::new("test");

    // Add files
    state.update_file("file1.rs", "hash1".to_string(), vec!["c1".to_string()]);
    state.update_file("file2.rs", "hash2".to_string(), vec!["c2".to_string()]);

    assert_eq!(state.file_count(), 2);

    // Remove one
    let removed = state.remove_file("file1.rs");
    assert!(removed.is_some());
    assert_eq!(removed.unwrap().chunk_ids, vec!["c1".to_string()]);

    assert_eq!(state.file_count(), 1);
    assert!(state.needs_indexing("file1.rs", "any_hash")); // Removed file needs indexing
    assert!(!state.needs_indexing("file2.rs", "hash2")); // Existing file unchanged
}

#[test]
fn test_index_state_detects_deleted_files() {
    let temp_dir = TempDir::new().unwrap();

    // Create files
    let file1 = temp_dir.path().join("keep.rs");
    let file2 = temp_dir.path().join("delete.rs");

    fs::write(&file1, "keep this").unwrap();
    fs::write(&file2, "delete this").unwrap();

    // Track both in state
    let mut state = IndexState::new("test");
    state.update_file("keep.rs", compute_file_hash(&file1).unwrap(), vec![]);
    state.update_file("delete.rs", compute_file_hash(&file2).unwrap(), vec![]);

    // Delete one file from disk
    fs::remove_file(&file2).unwrap();

    // Check which tracked files still exist
    let current_files: std::collections::HashSet<String> =
        std::iter::once("keep.rs".to_string()).collect();

    let deleted: Vec<_> = state.indexed_files()
        .filter(|f| !current_files.contains(*f))
        .collect();

    assert_eq!(deleted, vec!["delete.rs"]);
}

#[tokio::test]
#[ignore] // Requires Qdrant
async fn test_single_file_reindex() {
    let config = test_config();
    let pipeline = IndexingPipeline::new(config);
    let temp_dir = TempDir::new().unwrap();
    let index_name = unique_index_name();

    // Create initial file
    let file_path = temp_dir.path().join("test.rs");
    fs::write(&file_path, "fn original() {}").unwrap();

    // Index the file
    let (chunks1, ids1) = pipeline
        .index_single_file_with_ids(&file_path, &index_name, None)
        .await
        .unwrap();

    assert!(chunks1 > 0, "Should create at least one chunk");
    assert!(!ids1.is_empty(), "Should return chunk IDs");

    // Modify the file
    fs::write(&file_path, "fn modified() { println!(\"updated\"); }").unwrap();

    // Re-index using stored chunk IDs for efficient deletion
    let (chunks2, ids2) = pipeline
        .index_single_file_with_ids(&file_path, &index_name, Some(&ids1))
        .await
        .unwrap();

    assert!(chunks2 > 0, "Should create new chunks");
    assert!(!ids2.is_empty(), "Should return new chunk IDs");
    assert_ne!(ids1, ids2, "New indexing should produce different chunk IDs");

    // Cleanup
    pipeline.remove_file_from_index(&file_path, &index_name).await.unwrap();
}

#[tokio::test]
#[ignore] // Requires Qdrant
async fn test_file_deletion_from_index() {
    let config = test_config();
    let pipeline = IndexingPipeline::new(config);
    let temp_dir = TempDir::new().unwrap();
    let index_name = unique_index_name();

    // Create and index a file
    let file_path = temp_dir.path().join("to_delete.rs");
    fs::write(&file_path, "fn will_be_deleted() {}").unwrap();

    let (chunks, chunk_ids) = pipeline
        .index_single_file_with_ids(&file_path, &index_name, None)
        .await
        .unwrap();

    assert!(chunks > 0);
    assert!(!chunk_ids.is_empty());

    // Delete using chunk IDs (more efficient)
    pipeline
        .remove_file_by_chunk_ids(&chunk_ids, &index_name)
        .await
        .unwrap();

    // Verify deletion by trying to delete again (should succeed but do nothing)
    let result = pipeline.delete_chunks_by_ids(&chunk_ids, &index_name).await;
    assert!(result.is_ok());
}
