//! Discovery functions for finding specs and changes.

use anyhow::Result;
use std::path::{Path, PathBuf};

/// Type of item in the openspec directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemType {
    /// A spec definition
    Spec,
    /// An active change
    Change,
    /// An archived change
    Archive,
}

/// Information about a discovered item.
#[derive(Debug, Clone)]
pub struct DiscoveredItem {
    /// Item name (directory name)
    pub name: String,
    /// Full path to the item directory
    pub path: PathBuf,
    /// Type of item
    pub item_type: ItemType,
}

/// Find the openspec root directory from a starting path.
pub fn find_openspec_root(start: &Path) -> Option<PathBuf> {
    // Check if the path itself contains openspec structure
    let openspec_dir = start.join("openspec");
    if openspec_dir.is_dir() {
        return Some(openspec_dir);
    }

    // Check if we're already in an openspec directory
    if start.join("specs").is_dir() || start.join("changes").is_dir() {
        return Some(start.to_path_buf());
    }

    // Walk up the tree
    let mut current = start.to_path_buf();
    while let Some(parent) = current.parent() {
        let openspec_dir = parent.join("openspec");
        if openspec_dir.is_dir() {
            return Some(openspec_dir);
        }
        current = parent.to_path_buf();
    }

    None
}

/// Discover all specs in an openspec directory.
pub fn discover_specs(openspec_root: &Path) -> Result<Vec<DiscoveredItem>> {
    let specs_dir = openspec_root.join("specs");
    let mut items = Vec::new();

    if specs_dir.is_dir() {
        for entry in std::fs::read_dir(&specs_dir)? {
            let entry = entry?;
            let path = entry.path();

            if path.is_dir() {
                // Check for spec.md file
                let spec_file = path.join("spec.md");
                if spec_file.exists() {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or_default()
                        .to_string();

                    items.push(DiscoveredItem {
                        name,
                        path,
                        item_type: ItemType::Spec,
                    });
                }
            }
        }
    }

    items.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(items)
}

/// Discover all changes in an openspec directory.
pub fn discover_changes(openspec_root: &Path, include_archive: bool) -> Result<Vec<DiscoveredItem>> {
    let changes_dir = openspec_root.join("changes");
    let mut items = Vec::new();

    if changes_dir.is_dir() {
        for entry in std::fs::read_dir(&changes_dir)? {
            let entry = entry?;
            let path = entry.path();

            if path.is_dir() {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
                    .to_string();

                // Skip archive directory unless requested
                if name == "archive" {
                    if include_archive {
                        // Discover archived changes
                        for archive_entry in std::fs::read_dir(&path)? {
                            let archive_entry = archive_entry?;
                            let archive_path = archive_entry.path();

                            if archive_path.is_dir() {
                                let archive_name = archive_path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or_default()
                                    .to_string();

                                items.push(DiscoveredItem {
                                    name: archive_name,
                                    path: archive_path,
                                    item_type: ItemType::Archive,
                                });
                            }
                        }
                    }
                    continue;
                }

                // Check for proposal.md or tasks.md
                let has_proposal = path.join("proposal.md").exists();
                let has_tasks = path.join("tasks.md").exists();

                if has_proposal || has_tasks {
                    items.push(DiscoveredItem {
                        name,
                        path,
                        item_type: ItemType::Change,
                    });
                }
            }
        }
    }

    items.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(items)
}

/// Find a specific item by name (tries changes first, then specs).
pub fn find_item(openspec_root: &Path, name: &str) -> Option<DiscoveredItem> {
    // Check changes first
    let changes = discover_changes(openspec_root, false).ok()?;
    if let Some(item) = changes.into_iter().find(|i| i.name == name) {
        return Some(item);
    }

    // Check specs
    let specs = discover_specs(openspec_root).ok()?;
    specs.into_iter().find(|i| i.name == name)
}

/// Find a spec by name.
pub fn find_spec(openspec_root: &Path, name: &str) -> Option<DiscoveredItem> {
    let specs = discover_specs(openspec_root).ok()?;
    specs.into_iter().find(|i| i.name == name)
}

/// Find a change by name.
pub fn find_change(openspec_root: &Path, name: &str) -> Option<DiscoveredItem> {
    let changes = discover_changes(openspec_root, true).ok()?;
    changes.into_iter().find(|i| i.name == name || i.name.ends_with(&format!("-{}", name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn create_test_structure(dir: &Path) {
        let openspec = dir.join("openspec");
        std::fs::create_dir_all(openspec.join("specs/auth")).unwrap();
        std::fs::create_dir_all(openspec.join("changes/add-feature")).unwrap();
        std::fs::create_dir_all(openspec.join("changes/archive/2024-01-01-old")).unwrap();

        std::fs::write(openspec.join("specs/auth/spec.md"), "# Auth").unwrap();
        std::fs::write(openspec.join("changes/add-feature/proposal.md"), "# Change").unwrap();
        std::fs::write(openspec.join("changes/archive/2024-01-01-old/proposal.md"), "# Old").unwrap();
    }

    #[test]
    fn test_discover_specs() {
        let dir = tempdir().unwrap();
        create_test_structure(dir.path());

        let specs = discover_specs(&dir.path().join("openspec")).unwrap();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].name, "auth");
    }

    #[test]
    fn test_discover_changes() {
        let dir = tempdir().unwrap();
        create_test_structure(dir.path());

        let changes = discover_changes(&dir.path().join("openspec"), false).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].name, "add-feature");

        // With archive
        let all = discover_changes(&dir.path().join("openspec"), true).unwrap();
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn test_find_openspec_root() {
        let dir = tempdir().unwrap();
        create_test_structure(dir.path());

        let root = find_openspec_root(dir.path());
        assert!(root.is_some());
        assert!(root.unwrap().ends_with("openspec"));
    }
}
