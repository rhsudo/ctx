use anyhow::Result;
use ignore::WalkBuilder;
use std::path::{Path, PathBuf};

use ctx_core::config::IndexingConfig;

/// Handles file discovery with glob patterns and ignore rules
pub struct FileDiscovery {
    config: IndexingConfig,
}

impl FileDiscovery {
    pub fn new(config: IndexingConfig) -> Self {
        Self { config }
    }

    /// Discover all files to index in the given directory
    pub fn discover(&self, root: &Path) -> Result<Vec<PathBuf>> {
        let mut files = Vec::new();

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

            files.push(path.to_path_buf());
        }

        tracing::info!("Discovered {} files to index", files.len());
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
}
