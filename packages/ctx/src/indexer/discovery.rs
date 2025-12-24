use anyhow::Result;
use ignore::WalkBuilder;
use std::path::{Path, PathBuf};

use ctx_core::config::IndexingConfig;

use super::content_type::{ContentType, ContentTypeClassifier};

/// Handles file discovery with glob patterns and ignore rules
pub struct FileDiscovery {
    config: IndexingConfig,
    content_classifier: ContentTypeClassifier,
}

impl FileDiscovery {
    pub fn new(config: IndexingConfig) -> Self {
        Self {
            config,
            content_classifier: ContentTypeClassifier::new(),
        }
    }

    /// Discover all files to index in the given directory
    pub fn discover(&self, root: &Path) -> Result<Vec<PathBuf>> {
        let mut files = Vec::new();
        let mut test_files_excluded = 0usize;

        let walker = WalkBuilder::new(root)
            .hidden(false)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .build();

        for entry in walker {
            let entry = entry?;
            let path = entry.path();

            // Skip directories
            if path.is_dir() {
                continue;
            }

            // Check if file matches include patterns
            if !self.matches_include_patterns(path) {
                continue;
            }

            // Check if file matches ignore patterns
            if self.matches_ignore_patterns(path) {
                continue;
            }

            // Filter out test files if exclude_tests is enabled
            if self.config.exclude_tests {
                let content_type = self.content_classifier.classify(path);
                if content_type == ContentType::Test {
                    test_files_excluded += 1;
                    continue;
                }
            }

            files.push(path.to_path_buf());
        }

        if test_files_excluded > 0 {
            tracing::info!(
                "Discovered {} files to index ({} test files excluded)",
                files.len(),
                test_files_excluded
            );
        } else {
            tracing::info!("Discovered {} files to index", files.len());
        }
        Ok(files)
    }

    fn matches_include_patterns(&self, path: &Path) -> bool {
        let path_str = path.to_string_lossy();
        let file_name = path.file_name().map(|n| n.to_string_lossy());

        for pattern in &self.config.file_patterns {
            // Simple glob matching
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

    fn matches_ignore_patterns(&self, path: &Path) -> bool {
        let path_str = path.to_string_lossy();

        for pattern in &self.config.ignore_patterns {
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

/// Simple glob pattern matching
fn glob_match(pattern: &str, text: &str) -> bool {
    // Handle simple extension patterns
    if pattern.starts_with("*.") {
        return text.ends_with(&pattern[1..]);
    }

    // Handle directory patterns
    if pattern.ends_with('/') {
        let dir = pattern.trim_end_matches('/');
        return text.contains(&format!("/{}", dir)) || text.contains(&format!("\\{}", dir));
    }

    // Simple contains for now
    text.contains(pattern.trim_matches('*'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_glob_match_extension() {
        assert!(glob_match("*.rs", "main.rs"));
        assert!(glob_match("*.rs", "/path/to/main.rs"));
        assert!(!glob_match("*.rs", "main.py"));
    }

    #[test]
    fn test_glob_match_directory() {
        assert!(glob_match(
            "node_modules/",
            "/project/node_modules/index.js"
        ));
        assert!(!glob_match("node_modules/", "/project/src/index.js"));
    }

    #[test]
    fn test_exclude_tests_default_enabled() {
        // Default config should have exclude_tests = true
        let config = IndexingConfig::default();
        assert!(config.exclude_tests);
    }

    #[test]
    fn test_file_discovery_new_creates_classifier() {
        let config = IndexingConfig::default();
        let discovery = FileDiscovery::new(config);
        // Just verify construction succeeds with the new classifier field
        assert!(discovery.config.exclude_tests);
    }

    #[test]
    fn test_file_discovery_excludes_tests_when_enabled() {
        use std::fs;
        use tempfile::TempDir;

        let temp_dir = TempDir::new().unwrap();
        let root = temp_dir.path();

        // Create a production file
        let prod_file = root.join("src");
        fs::create_dir_all(&prod_file).unwrap();
        fs::write(prod_file.join("main.rs"), "fn main() {}").unwrap();

        // Create a test file (using _test.rs pattern that Probe detects)
        fs::write(prod_file.join("main_test.rs"), "#[test] fn test_it() {}").unwrap();

        // Test with exclude_tests = true (default)
        let mut config = IndexingConfig::default();
        config.exclude_tests = true;
        let discovery = FileDiscovery::new(config);
        let files = discovery.discover(root).unwrap();

        // Should only include non-test file
        assert_eq!(files.len(), 1);
        assert!(files[0].to_string_lossy().contains("main.rs"));
        assert!(!files[0].to_string_lossy().contains("test"));
    }

    #[test]
    fn test_file_discovery_includes_tests_when_disabled() {
        use std::fs;
        use tempfile::TempDir;

        let temp_dir = TempDir::new().unwrap();
        let root = temp_dir.path();

        // Create a production file
        let prod_file = root.join("src");
        fs::create_dir_all(&prod_file).unwrap();
        fs::write(prod_file.join("main.rs"), "fn main() {}").unwrap();

        // Create a test file
        fs::write(prod_file.join("main_test.rs"), "#[test] fn test_it() {}").unwrap();

        // Test with exclude_tests = false
        let mut config = IndexingConfig::default();
        config.exclude_tests = false;
        let discovery = FileDiscovery::new(config);
        let files = discovery.discover(root).unwrap();

        // Should include both files
        assert_eq!(files.len(), 2);
    }
}
