use anyhow::Result;
use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{new_debouncer, DebouncedEvent, DebouncedEventKind, Debouncer};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use ctx_core::config::IndexingConfig;

use super::content_type::{ContentType, ContentTypeClassifier};

/// Event types for file changes that need processing
#[derive(Debug, Clone)]
pub enum WatchEvent {
    /// File was created or modified - needs (re)indexing
    Modified(PathBuf),
    /// File was deleted - needs removal from index
    Deleted(PathBuf),
}

/// File system watcher with debouncing and pattern filtering
pub struct FileWatcher {
    config: IndexingConfig,
    root: PathBuf,
    debounce_ms: u64,
}

impl FileWatcher {
    pub fn new(config: IndexingConfig, root: PathBuf, debounce_ms: u64) -> Self {
        Self {
            config,
            root,
            debounce_ms,
        }
    }

    /// Start watching and return a receiver for filtered events
    pub fn watch(self) -> Result<(Debouncer<RecommendedWatcher>, Receiver<WatchEvent>)> {
        let (tx, rx) = channel();
        let (event_tx, event_rx) = channel::<Result<Vec<DebouncedEvent>, notify::Error>>();

        // Create debounced watcher
        let debounce_duration = Duration::from_millis(self.debounce_ms);
        let mut debouncer = new_debouncer(debounce_duration, move |res| {
            let _ = event_tx.send(res);
        })?;

        // Start watching the root directory
        debouncer
            .watcher()
            .watch(&self.root, RecursiveMode::Recursive)?;

        tracing::info!(
            "Watching {} with {}ms debounce",
            self.root.display(),
            self.debounce_ms
        );

        // Spawn thread to filter and forward events
        let config = self.config.clone();
        let root = self.root.clone();
        std::thread::spawn(move || {
            for result in event_rx {
                match result {
                    Ok(events) => {
                        for event in events {
                            if let Some(watch_event) =
                                Self::filter_event(&event.path, &event.kind, &config, &root)
                            {
                                if tx.send(watch_event).is_err() {
                                    // Receiver dropped, exit thread
                                    return;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        tracing::warn!("Watch error: {}", e);
                    }
                }
            }
        });

        Ok((debouncer, rx))
    }

    /// Filter an event based on include/ignore patterns and event type
    fn filter_event(
        path: &Path,
        kind: &DebouncedEventKind,
        config: &IndexingConfig,
        root: &Path,
    ) -> Option<WatchEvent> {
        // Skip directories
        if path.is_dir() {
            return None;
        }

        // Check if file matches include patterns
        if !Self::matches_include_patterns(path, config) {
            return None;
        }

        // Check if file matches ignore patterns
        if Self::matches_ignore_patterns(path, config) {
            return None;
        }

        // Filter out test files if exclude_tests is enabled
        if config.exclude_tests {
            let classifier = ContentTypeClassifier::new();
            if classifier.classify(path) == ContentType::Test {
                return None;
            }
        }

        // Make path relative to root for consistency
        let relative_path = path.strip_prefix(root).unwrap_or(path);
        let full_path = root.join(relative_path);

        // DebouncedEventKind only has Any and AnyContinuous - check file existence
        match kind {
            DebouncedEventKind::Any | DebouncedEventKind::AnyContinuous => {
                if full_path.exists() {
                    Some(WatchEvent::Modified(full_path))
                } else {
                    Some(WatchEvent::Deleted(full_path))
                }
            }
            // Handle future variants (non-exhaustive enum)
            _ => None,
        }
    }

    fn matches_include_patterns(path: &Path, config: &IndexingConfig) -> bool {
        let path_str = path.to_string_lossy();
        let file_name = path.file_name().map(|n| n.to_string_lossy());

        for pattern in &config.file_patterns {
            if let Some(ref name) = file_name {
                if pattern.starts_with("*.") {
                    let ext = &pattern[1..]; // includes the dot
                    if name.ends_with(ext) {
                        return true;
                    }
                } else if glob_match(pattern, &path_str) {
                    return true;
                }
            }
        }

        false
    }

    fn matches_ignore_patterns(path: &Path, config: &IndexingConfig) -> bool {
        let path_str = path.to_string_lossy();

        for pattern in &config.ignore_patterns {
            // Directory pattern (ends with /)
            if pattern.ends_with('/') {
                let dir_pattern = pattern.trim_end_matches('/');
                if path_str.contains(&format!("/{}/", dir_pattern))
                    || path_str.contains(&format!("\\{}\\", dir_pattern))
                {
                    return true;
                }
            } else if glob_match(pattern, &path_str) {
                return true;
            }
        }

        false
    }
}

/// Simple glob pattern matching (reused from discovery.rs)
fn glob_match(pattern: &str, text: &str) -> bool {
    if pattern.starts_with("*.") {
        return text.ends_with(&pattern[1..]);
    }

    if pattern.ends_with('/') {
        let dir = pattern.trim_end_matches('/');
        return text.contains(&format!("/{}", dir)) || text.contains(&format!("\\{}", dir));
    }

    text.contains(pattern.trim_matches('*'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_matches_include_patterns() {
        let config = IndexingConfig {
            file_patterns: vec!["*.rs".to_string(), "*.py".to_string()],
            ignore_patterns: vec![],
            ..Default::default()
        };

        assert!(FileWatcher::matches_include_patterns(
            Path::new("/path/to/main.rs"),
            &config
        ));
        assert!(FileWatcher::matches_include_patterns(
            Path::new("/path/to/script.py"),
            &config
        ));
        assert!(!FileWatcher::matches_include_patterns(
            Path::new("/path/to/style.css"),
            &config
        ));
    }

    #[test]
    fn test_matches_ignore_patterns() {
        let config = IndexingConfig {
            file_patterns: vec![],
            ignore_patterns: vec!["target/".to_string(), "*.lock".to_string()],
            ..Default::default()
        };

        assert!(FileWatcher::matches_ignore_patterns(
            Path::new("/project/target/debug/main"),
            &config
        ));
        assert!(FileWatcher::matches_ignore_patterns(
            Path::new("/project/Cargo.lock"),
            &config
        ));
        assert!(!FileWatcher::matches_ignore_patterns(
            Path::new("/project/src/main.rs"),
            &config
        ));
    }
}
