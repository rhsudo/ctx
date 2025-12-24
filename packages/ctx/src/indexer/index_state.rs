//! Index state tracking for incremental indexing.
//!
//! Tracks which files have been indexed, their content hashes, and chunk IDs
//! to enable efficient delta detection and updates.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// State of an indexed file
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FileState {
    /// Content hash (SHA256 hex string)
    pub hash: String,
    /// Unix timestamp when the file was last indexed
    pub indexed_at: u64,
    /// Chunk IDs created for this file (for efficient deletion)
    pub chunk_ids: Vec<String>,
}

/// Persistent state tracking for incremental indexing
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct IndexState {
    /// Map of relative file paths to their indexed state
    pub files: HashMap<String, FileState>,
    /// Schema version for migration support
    #[serde(default = "default_version")]
    pub version: u32,
    /// Collection name this state is for
    #[serde(default)]
    pub collection_name: String,
}

fn default_version() -> u32 {
    1
}

impl IndexState {
    /// Create a new empty index state
    pub fn new(collection_name: &str) -> Self {
        Self {
            files: HashMap::new(),
            version: 1,
            collection_name: collection_name.to_string(),
        }
    }

    /// Check if a file needs re-indexing based on its content hash
    pub fn needs_indexing(&self, rel_path: &str, current_hash: &str) -> bool {
        match self.files.get(rel_path) {
            Some(state) => state.hash != current_hash,
            None => true, // File not indexed yet
        }
    }

    /// Update state for a file after indexing
    pub fn update_file(&mut self, rel_path: &str, hash: String, chunk_ids: Vec<String>) {
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        self.files.insert(
            rel_path.to_string(),
            FileState {
                hash,
                indexed_at: now,
                chunk_ids,
            },
        );
    }

    /// Remove a file from the state (e.g., after deletion)
    pub fn remove_file(&mut self, rel_path: &str) -> Option<FileState> {
        self.files.remove(rel_path)
    }

    /// Get chunk IDs for a file (for deletion before re-indexing)
    pub fn get_chunk_ids(&self, rel_path: &str) -> Option<&[String]> {
        self.files.get(rel_path).map(|s| s.chunk_ids.as_slice())
    }

    /// Get all indexed file paths
    pub fn indexed_files(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(|s| s.as_str())
    }

    /// Get count of indexed files
    pub fn file_count(&self) -> usize {
        self.files.len()
    }
}

/// Storage backend for index state
pub trait IndexStateStorage: Send + Sync {
    /// Load index state from storage
    fn load(&self) -> Result<IndexState>;

    /// Save index state to storage
    fn save(&self, state: &IndexState) -> Result<()>;

    /// Check if state exists
    fn exists(&self) -> bool;
}

/// JSON file-based storage for index state
pub struct JsonFileStorage {
    path: PathBuf,
}

impl JsonFileStorage {
    /// Create storage at the given path
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Create storage in the .ctx directory for a project
    pub fn for_project(project_root: &Path, collection_name: &str) -> Self {
        let ctx_dir = project_root.join(".ctx");
        let filename = format!("index_state_{}.json", collection_name);
        Self::new(ctx_dir.join(filename))
    }
}

impl IndexStateStorage for JsonFileStorage {
    fn load(&self) -> Result<IndexState> {
        if !self.path.exists() {
            return Ok(IndexState::default());
        }

        let file = File::open(&self.path)?;
        let reader = BufReader::new(file);
        let state: IndexState = serde_json::from_reader(reader)?;
        Ok(state)
    }

    fn save(&self, state: &IndexState) -> Result<()> {
        // Ensure parent directory exists
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }

        let json = serde_json::to_string_pretty(state)?;
        fs::write(&self.path, json)?;
        Ok(())
    }

    fn exists(&self) -> bool {
        self.path.exists()
    }
}

/// Compute SHA256 hash of a file's contents
pub fn compute_file_hash(path: &Path) -> Result<String> {
    let file = File::open(path)?;
    let mut reader = BufReader::with_capacity(64 * 1024, file); // 64KB buffer
    let mut hasher = Sha256::new();

    let mut buffer = [0u8; 64 * 1024];
    loop {
        let bytes_read = reader.read(&mut buffer)?;
        if bytes_read == 0 {
            break;
        }
        hasher.update(&buffer[..bytes_read]);
    }

    let hash = hasher.finalize();
    Ok(hex::encode(&hash))
}

/// Batch compute hashes for multiple files in parallel using rayon
pub fn compute_file_hashes_parallel(paths: &[PathBuf]) -> Vec<(PathBuf, Result<String>)> {
    use rayon::prelude::*;

    paths
        .par_iter()
        .map(|path| {
            let hash = compute_file_hash(path);
            (path.clone(), hash)
        })
        .collect()
}

// Inline hex encoding to avoid adding a dependency
mod hex {
    pub fn encode(bytes: &[u8]) -> String {
        const HEX_CHARS: &[u8; 16] = b"0123456789abcdef";
        let mut hex = String::with_capacity(bytes.len() * 2);
        for &byte in bytes {
            hex.push(HEX_CHARS[(byte >> 4) as usize] as char);
            hex.push(HEX_CHARS[(byte & 0x0f) as usize] as char);
        }
        hex
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::TempDir;

    #[test]
    fn test_index_state_new() {
        let state = IndexState::new("test_collection");
        assert_eq!(state.collection_name, "test_collection");
        assert_eq!(state.version, 1);
        assert!(state.files.is_empty());
    }

    #[test]
    fn test_needs_indexing_new_file() {
        let state = IndexState::new("test");
        assert!(state.needs_indexing("src/main.rs", "abc123"));
    }

    #[test]
    fn test_needs_indexing_unchanged_file() {
        let mut state = IndexState::new("test");
        state.update_file("src/main.rs", "abc123".to_string(), vec![]);
        assert!(!state.needs_indexing("src/main.rs", "abc123"));
    }

    #[test]
    fn test_needs_indexing_changed_file() {
        let mut state = IndexState::new("test");
        state.update_file("src/main.rs", "abc123".to_string(), vec![]);
        assert!(state.needs_indexing("src/main.rs", "def456"));
    }

    #[test]
    fn test_update_file() {
        let mut state = IndexState::new("test");
        let chunk_ids = vec!["chunk1".to_string(), "chunk2".to_string()];
        state.update_file("src/main.rs", "abc123".to_string(), chunk_ids.clone());

        let file_state = state.files.get("src/main.rs").unwrap();
        assert_eq!(file_state.hash, "abc123");
        assert_eq!(file_state.chunk_ids, chunk_ids);
        assert!(file_state.indexed_at > 0);
    }

    #[test]
    fn test_remove_file() {
        let mut state = IndexState::new("test");
        state.update_file("src/main.rs", "abc123".to_string(), vec![]);

        let removed = state.remove_file("src/main.rs");
        assert!(removed.is_some());
        assert!(state.files.is_empty());
    }

    #[test]
    fn test_get_chunk_ids() {
        let mut state = IndexState::new("test");
        let chunk_ids = vec!["chunk1".to_string(), "chunk2".to_string()];
        state.update_file("src/main.rs", "abc123".to_string(), chunk_ids.clone());

        assert_eq!(
            state.get_chunk_ids("src/main.rs"),
            Some(chunk_ids.as_slice())
        );
        assert_eq!(state.get_chunk_ids("nonexistent.rs"), None);
    }

    #[test]
    fn test_json_storage_save_load() {
        let temp_dir = TempDir::new().unwrap();
        let storage = JsonFileStorage::new(temp_dir.path().join("state.json"));

        let mut state = IndexState::new("test_collection");
        state.update_file(
            "src/main.rs",
            "abc123".to_string(),
            vec!["chunk1".to_string()],
        );

        storage.save(&state).unwrap();
        assert!(storage.exists());

        let loaded = storage.load().unwrap();
        assert_eq!(loaded.collection_name, "test_collection");
        assert_eq!(loaded.files.len(), 1);
        assert_eq!(loaded.files.get("src/main.rs").unwrap().hash, "abc123");
    }

    #[test]
    fn test_json_storage_load_nonexistent() {
        let temp_dir = TempDir::new().unwrap();
        let storage = JsonFileStorage::new(temp_dir.path().join("nonexistent.json"));

        let state = storage.load().unwrap();
        assert!(state.files.is_empty());
    }

    #[test]
    fn test_compute_file_hash() {
        let temp_dir = TempDir::new().unwrap();
        let file_path = temp_dir.path().join("test.txt");
        let mut file = File::create(&file_path).unwrap();
        file.write_all(b"hello world").unwrap();
        drop(file);

        let hash = compute_file_hash(&file_path).unwrap();
        // SHA256 of "hello world"
        assert_eq!(
            hash,
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );
    }

    #[test]
    fn test_compute_file_hash_empty() {
        let temp_dir = TempDir::new().unwrap();
        let file_path = temp_dir.path().join("empty.txt");
        File::create(&file_path).unwrap();

        let hash = compute_file_hash(&file_path).unwrap();
        // SHA256 of empty file
        assert_eq!(
            hash,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn test_file_state_serialization() {
        let state = FileState {
            hash: "abc123".to_string(),
            indexed_at: 1234567890,
            chunk_ids: vec!["chunk1".to_string(), "chunk2".to_string()],
        };

        let json = serde_json::to_string(&state).unwrap();
        let deserialized: FileState = serde_json::from_str(&json).unwrap();
        assert_eq!(state, deserialized);
    }

    #[test]
    fn test_indexed_files() {
        let mut state = IndexState::new("test");
        state.update_file("src/main.rs", "hash1".to_string(), vec![]);
        state.update_file("src/lib.rs", "hash2".to_string(), vec![]);

        let files: Vec<&str> = state.indexed_files().collect();
        assert_eq!(files.len(), 2);
        assert!(files.contains(&"src/main.rs"));
        assert!(files.contains(&"src/lib.rs"));
    }

    #[test]
    fn test_compute_file_hashes_parallel() {
        let temp_dir = TempDir::new().unwrap();

        // Create multiple test files
        let file1 = temp_dir.path().join("file1.txt");
        let file2 = temp_dir.path().join("file2.txt");
        let file3 = temp_dir.path().join("file3.txt");

        std::fs::write(&file1, b"content one").unwrap();
        std::fs::write(&file2, b"content two").unwrap();
        std::fs::write(&file3, b"content three").unwrap();

        let paths = vec![file1.clone(), file2.clone(), file3.clone()];
        let results = compute_file_hashes_parallel(&paths);

        assert_eq!(results.len(), 3);

        // All should succeed
        for (_, result) in &results {
            assert!(result.is_ok());
        }

        // Verify hashes are consistent
        let hash1 = compute_file_hash(&file1).unwrap();
        let hash2 = compute_file_hash(&file2).unwrap();
        let hash3 = compute_file_hash(&file3).unwrap();

        // Find each result and compare
        for (path, result) in &results {
            let hash = result.as_ref().unwrap();
            if path == &file1 {
                assert_eq!(hash, &hash1);
            } else if path == &file2 {
                assert_eq!(hash, &hash2);
            } else if path == &file3 {
                assert_eq!(hash, &hash3);
            }
        }
    }

    #[test]
    fn test_compute_file_hashes_parallel_with_missing_file() {
        let temp_dir = TempDir::new().unwrap();

        let existing = temp_dir.path().join("exists.txt");
        let missing = temp_dir.path().join("missing.txt");

        std::fs::write(&existing, b"content").unwrap();

        let paths = vec![existing.clone(), missing];
        let results = compute_file_hashes_parallel(&paths);

        assert_eq!(results.len(), 2);

        // One should succeed, one should fail
        let success_count = results.iter().filter(|(_, r)| r.is_ok()).count();
        let error_count = results.iter().filter(|(_, r)| r.is_err()).count();

        assert_eq!(success_count, 1);
        assert_eq!(error_count, 1);
    }
}
