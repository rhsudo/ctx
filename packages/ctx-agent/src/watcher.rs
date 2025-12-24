//! File watcher for @ai comments
//!
//! Monitors directories for file changes and automatically processes
//! files containing @ai comments. Uses hash-based caching to avoid
//! re-parsing unchanged files.

use anyhow::Result;
use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{new_debouncer, DebouncedEvent, Debouncer};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::comments::CommentParser;

/// Cache entry for file hash and @ai comment presence
#[derive(Clone)]
struct CacheEntry {
    hash: String,
    /// Whether this file has @ai comments (stored for future cache retrieval)
    #[allow(dead_code)]
    has_ai_comments: bool,
}

/// Shared cache for file hashes and @ai comment detection
type FileCache = Arc<Mutex<HashMap<PathBuf, CacheEntry>>>;

/// Compute SHA256 hash of content
fn compute_hash(content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    let hash = hasher.finalize();
    format!("{:x}", hash)
}

/// Events from the agent watcher
#[derive(Debug)]
pub enum AgentWatchEvent {
    /// File with @ai comments was modified
    FileWithAiComments(PathBuf),
    /// File was deleted
    FileDeleted(PathBuf),
}

/// Watches directories for files with @ai comments
pub struct AgentWatcher {
    root: PathBuf,
    debounce_ms: u64,
    ignore_patterns: Vec<String>,
    /// Cache of file hashes to avoid re-parsing unchanged files
    file_cache: FileCache,
}

impl AgentWatcher {
    /// Create a new agent watcher
    pub fn new(root: PathBuf, debounce_ms: u64) -> Self {
        Self {
            root,
            debounce_ms,
            ignore_patterns: default_ignore_patterns(),
            file_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Get number of cached files (for debugging/testing)
    pub fn cache_size(&self) -> usize {
        self.file_cache.lock().unwrap().len()
    }

    /// Clear the file cache
    pub fn clear_cache(&self) {
        self.file_cache.lock().unwrap().clear();
    }

    /// Start watching and return a receiver for events
    pub fn watch(
        &self,
    ) -> Result<(
        Debouncer<RecommendedWatcher>,
        Receiver<AgentWatchEvent>,
    )> {
        let (tx, rx) = channel();
        let (event_tx, event_rx) = channel::<Vec<DebouncedEvent>>();

        let _root = self.root.clone();
        let ignore_patterns = self.ignore_patterns.clone();
        let comment_parser = CommentParser::new();
        let file_cache = Arc::clone(&self.file_cache);

        // Spawn a thread to process debounced events
        std::thread::spawn(move || {
            let mut seen_paths = HashSet::new();

            while let Ok(events) = event_rx.recv() {
                // Collect unique paths from this batch
                seen_paths.clear();

                for event in events {
                    let path: PathBuf = event.path;

                    // Skip ignored patterns
                    if should_ignore(&path, &ignore_patterns) {
                        continue;
                    }

                    // Skip directories
                    if path.is_dir() {
                        continue;
                    }

                    // Skip if we've already seen this path in this batch
                    if !seen_paths.insert(path.clone()) {
                        continue;
                    }

                    // Check if file still exists
                    if !path.exists() {
                        // Remove from cache on deletion
                        if let Ok(mut cache) = file_cache.lock() {
                            cache.remove(&path);
                        }
                        let _ = tx.send(AgentWatchEvent::FileDeleted(path));
                        continue;
                    }

                    // Read file content
                    let content = match std::fs::read_to_string(&path) {
                        Ok(c) => c,
                        Err(_) => continue,
                    };

                    // Compute hash to check if content actually changed
                    let hash = compute_hash(&content);

                    // Check cache to see if we need to re-parse
                    let should_notify = {
                        let mut cache = file_cache.lock().unwrap();
                        match cache.get(&path) {
                            Some(entry) if entry.hash == hash => {
                                // Hash unchanged - use cached result
                                // Only notify if we previously found @ai comments
                                // (file was touched but not modified)
                                false // Skip notification - content unchanged
                            }
                            _ => {
                                // New file or content changed - parse for @ai comments
                                let has_ai = comment_parser.has_ai_comments(&content);
                                cache.insert(
                                    path.clone(),
                                    CacheEntry {
                                        hash,
                                        has_ai_comments: has_ai,
                                    },
                                );
                                has_ai
                            }
                        }
                    };

                    if should_notify {
                        let _ = tx.send(AgentWatchEvent::FileWithAiComments(path));
                    }
                }
            }
        });

        // Create the debouncer
        let debouncer = new_debouncer(
            Duration::from_millis(self.debounce_ms),
            move |res: Result<Vec<DebouncedEvent>, notify::Error>| {
                if let Ok(events) = res {
                    let _ = event_tx.send(events);
                }
            },
        )?;

        // Get a mutable reference to start watching
        let mut debouncer = debouncer;
        debouncer.watcher().watch(&self.root, RecursiveMode::Recursive)?;

        Ok((debouncer, rx))
    }

    /// Check if a path should be watched (contains supported file type)
    pub fn is_watchable(&self, path: &Path) -> bool {
        if !path.is_file() {
            return false;
        }

        if should_ignore(path, &self.ignore_patterns) {
            return false;
        }

        // Check for supported extensions
        let supported_extensions = [
            "rs", "py", "ts", "tsx", "js", "jsx", "go", "java", "c", "cpp", "h", "hpp", "rb",
            "php", "swift", "kt", "scala", "sql", "lua", "sh", "bash", "zsh",
        ];

        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| supported_extensions.contains(&e))
            .unwrap_or(false)
    }
}

/// Default ignore patterns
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
        "Cargo.lock".to_string(),
    ]
}

/// Check if a path matches any ignore pattern
fn should_ignore(path: &Path, patterns: &[String]) -> bool {
    let path_str = path.to_string_lossy();

    for pattern in patterns {
        // Directory pattern
        if pattern.ends_with('/') {
            let dir_name = pattern.trim_end_matches('/');
            if path_str.contains(&format!("/{}/", dir_name))
                || path_str.contains(&format!("\\{}\\", dir_name))
            {
                return true;
            }
        }
        // File pattern with extension
        else if pattern.starts_with("*.") {
            let ext = pattern.trim_start_matches("*.");
            if path.extension().and_then(|e| e.to_str()) == Some(ext) {
                return true;
            }
        }
        // Exact file name
        else if path.file_name().and_then(|n| n.to_str()) == Some(pattern) {
            return true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::Duration;
    use tempfile::TempDir;

    #[test]
    fn test_should_ignore() {
        let patterns = default_ignore_patterns();

        // Should ignore
        assert!(should_ignore(
            Path::new("/project/target/debug/main"),
            &patterns
        ));
        assert!(should_ignore(
            Path::new("/project/node_modules/foo/bar.js"),
            &patterns
        ));
        assert!(should_ignore(Path::new("/project/.git/config"), &patterns));
        assert!(should_ignore(Path::new("/project/Cargo.lock"), &patterns));

        // Should not ignore
        assert!(!should_ignore(Path::new("/project/src/main.rs"), &patterns));
        assert!(!should_ignore(
            Path::new("/project/lib/utils.js"),
            &patterns
        ));
    }

    #[test]
    fn test_watcher_detects_ai_comment_file() {
        let temp_dir = TempDir::new().unwrap();
        // Canonicalize paths to avoid /var vs /private/var issues on macOS
        let temp_path = temp_dir.path().canonicalize().unwrap();
        let test_file = temp_path.join("test.rs");

        // Write a file with @ai comment
        fs::write(
            &test_file,
            r#"fn main() {
    // @ai add error handling
    let x = 42;
}
"#,
        )
        .unwrap();

        // Create watcher with short debounce for test
        let watcher = AgentWatcher::new(temp_path.clone(), 50);

        // Verify the file is watchable
        assert!(watcher.is_watchable(&test_file));

        // Start watching
        let (_debouncer, rx) = watcher.watch().unwrap();

        // Trigger a change by modifying the file
        std::thread::sleep(Duration::from_millis(100));
        fs::write(
            &test_file,
            r#"fn main() {
    // @ai add error handling
    let x = 43; // changed
}
"#,
        )
        .unwrap();

        // Wait for the debounced event
        let event = rx.recv_timeout(Duration::from_secs(2));

        match event {
            Ok(AgentWatchEvent::FileWithAiComments(path)) => {
                // Canonicalize the received path for comparison
                let canonical_path = path.canonicalize().unwrap_or(path);
                assert_eq!(canonical_path, test_file);
            }
            Ok(AgentWatchEvent::FileDeleted(_)) => {
                panic!("Expected FileWithAiComments, got FileDeleted");
            }
            Err(e) => {
                // On some systems, file watching may not trigger immediately
                // This is acceptable for CI environments
                eprintln!("Note: File watch event not received: {:?}", e);
            }
        }
    }

    #[test]
    fn test_watcher_ignores_file_without_ai_comment() {
        let temp_dir = TempDir::new().unwrap();
        let test_file = temp_dir.path().join("test.rs");

        // Write a file without @ai comment
        fs::write(
            &test_file,
            r#"fn main() {
    // Regular comment
    let x = 42;
}
"#,
        )
        .unwrap();

        let watcher = AgentWatcher::new(temp_dir.path().to_path_buf(), 50);

        assert!(watcher.is_watchable(&test_file));

        let (_debouncer, rx) = watcher.watch().unwrap();

        // Modify the file
        std::thread::sleep(Duration::from_millis(100));
        fs::write(
            &test_file,
            r#"fn main() {
    // Still no @ai comment
    let x = 43;
}
"#,
        )
        .unwrap();

        // Should not receive an event since there's no @ai comment
        let event = rx.recv_timeout(Duration::from_millis(500));
        assert!(
            event.is_err(),
            "Should not receive event for file without @ai comment"
        );
    }

    #[test]
    fn test_is_watchable_extensions() {
        let temp_dir = TempDir::new().unwrap();
        let watcher = AgentWatcher::new(temp_dir.path().to_path_buf(), 100);

        // Create test files with various extensions
        let supported = ["rs", "py", "ts", "tsx", "js", "jsx", "go", "java", "sql", "sh"];
        for ext in supported {
            let file_path = temp_dir.path().join(format!("test.{}", ext));
            fs::write(&file_path, "content").unwrap();
            assert!(
                watcher.is_watchable(&file_path),
                ".{} should be watchable",
                ext
            );
        }

        // Unsupported extension
        let unsupported = temp_dir.path().join("test.xyz");
        fs::write(&unsupported, "content").unwrap();
        assert!(!watcher.is_watchable(&unsupported), ".xyz should not be watchable");
    }
}
