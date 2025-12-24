//! File watcher for @ai comments
//!
//! Monitors directories for file changes and automatically processes
//! files containing @ai comments.

use anyhow::Result;
use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{new_debouncer, DebouncedEvent, Debouncer};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use crate::comments::CommentParser;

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
}

impl AgentWatcher {
    /// Create a new agent watcher
    pub fn new(root: PathBuf, debounce_ms: u64) -> Self {
        Self {
            root,
            debounce_ms,
            ignore_patterns: default_ignore_patterns(),
        }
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
                        let _ = tx.send(AgentWatchEvent::FileDeleted(path));
                        continue;
                    }

                    // Check if file contains @ai comments
                    if let Ok(content) = std::fs::read_to_string(&path) {
                        if comment_parser.has_ai_comments(&content) {
                            let _ = tx.send(AgentWatchEvent::FileWithAiComments(path));
                        }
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
}
