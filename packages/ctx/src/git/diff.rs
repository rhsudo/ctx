//! Git diff analysis for changed files and lines

use super::repo::GitRepo;
use anyhow::Result;
use git2::DiffOptions;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Represents a file that changed between two commits
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangedFile {
    /// File path relative to repository root
    pub path: String,
    /// Type of change
    pub change_type: ChangeType,
    /// Number of lines added
    pub additions: u32,
    /// Number of lines deleted
    pub deletions: u32,
    /// Changed line ranges (for partial file analysis)
    pub changed_lines: Vec<LineChange>,
}

/// Type of file change
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChangeType {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
}

/// Represents a range of changed lines in a file
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LineChange {
    /// Starting line number (1-based)
    pub start_line: u32,
    /// Ending line number (1-based)
    pub end_line: u32,
    /// Whether lines were added, deleted, or modified
    pub change_type: LineChangeType,
}

/// Type of line change
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LineChangeType {
    Added,
    Deleted,
    Modified,
}

/// Represents a single line that was changed
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangedLine {
    /// File path
    pub file: String,
    /// Line number (1-based)
    pub line: u32,
    /// Type of change
    pub change_type: LineChangeType,
    /// Content of the line (if available)
    pub content: Option<String>,
}

/// Result of diff analysis
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffAnalysis {
    /// Base reference
    pub base_ref: String,
    /// Head reference
    pub head_ref: String,
    /// Files that changed
    pub changed_files: Vec<ChangedFile>,
    /// Total additions across all files
    pub total_additions: u32,
    /// Total deletions across all files
    pub total_deletions: u32,
    /// Summary of change types
    pub summary: DiffSummary,
}

/// Summary statistics for a diff
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffSummary {
    pub files_added: u32,
    pub files_modified: u32,
    pub files_deleted: u32,
    pub files_renamed: u32,
}

impl GitRepo {
    /// Analyze diff between two references
    pub fn diff_analyze(&self, base_ref: &str, head_ref: &str) -> Result<DiffAnalysis> {
        let base_oid = self.resolve_ref(base_ref)?;
        let head_oid = self.resolve_ref(head_ref)?;

        let base_commit = self.inner().find_commit(base_oid)?;
        let head_commit = self.inner().find_commit(head_oid)?;

        let base_tree = base_commit.tree()?;
        let head_tree = head_commit.tree()?;

        let mut opts = DiffOptions::new();
        opts.context_lines(3);

        let diff =
            self.inner()
                .diff_tree_to_tree(Some(&base_tree), Some(&head_tree), Some(&mut opts))?;

        let mut changed_files: Vec<ChangedFile> = Vec::new();
        let mut file_lines: HashMap<String, Vec<LineChange>> = HashMap::new();
        let mut total_additions = 0u32;
        let mut total_deletions = 0u32;
        let mut summary = DiffSummary {
            files_added: 0,
            files_modified: 0,
            files_deleted: 0,
            files_renamed: 0,
        };

        // First pass: collect file-level changes
        diff.foreach(
            &mut |delta, _| {
                let path = delta
                    .new_file()
                    .path()
                    .or_else(|| delta.old_file().path())
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default();

                let change_type = match delta.status() {
                    git2::Delta::Added => {
                        summary.files_added += 1;
                        ChangeType::Added
                    }
                    git2::Delta::Deleted => {
                        summary.files_deleted += 1;
                        ChangeType::Deleted
                    }
                    git2::Delta::Modified => {
                        summary.files_modified += 1;
                        ChangeType::Modified
                    }
                    git2::Delta::Renamed => {
                        summary.files_renamed += 1;
                        ChangeType::Renamed
                    }
                    git2::Delta::Copied => ChangeType::Copied,
                    _ => ChangeType::Modified,
                };

                changed_files.push(ChangedFile {
                    path: path.clone(),
                    change_type,
                    additions: 0,
                    deletions: 0,
                    changed_lines: vec![],
                });
                file_lines.insert(path, vec![]);

                true
            },
            None,
            None,
            None,
        )?;

        // Second pass: collect line-level changes
        let mut current_file = String::new();
        let mut current_hunk_start = 0u32;
        let mut current_hunk_end = 0u32;

        diff.print(git2::DiffFormat::Patch, |delta, hunk, line| {
            if let Some(path) = delta.new_file().path().or_else(|| delta.old_file().path()) {
                let file_path = path.to_string_lossy().to_string();

                if file_path != current_file {
                    // Save previous hunk if any
                    if current_hunk_end > 0 && !current_file.is_empty() {
                        if let Some(lines) = file_lines.get_mut(&current_file) {
                            lines.push(LineChange {
                                start_line: current_hunk_start,
                                end_line: current_hunk_end,
                                change_type: LineChangeType::Modified,
                            });
                        }
                    }
                    current_file = file_path;
                    current_hunk_start = 0;
                    current_hunk_end = 0;
                }

                if let Some(h) = hunk {
                    let new_start = h.new_start();
                    if current_hunk_start == 0 {
                        current_hunk_start = new_start;
                    }
                    current_hunk_end = new_start + h.new_lines();
                }

                // Count additions/deletions
                match line.origin() {
                    '+' => {
                        total_additions += 1;
                        if let Some(cf) = changed_files.iter_mut().find(|f| f.path == current_file)
                        {
                            cf.additions += 1;
                        }
                    }
                    '-' => {
                        total_deletions += 1;
                        if let Some(cf) = changed_files.iter_mut().find(|f| f.path == current_file)
                        {
                            cf.deletions += 1;
                        }
                    }
                    _ => {}
                }
            }
            true
        })?;

        // Save last hunk
        if current_hunk_end > 0 && !current_file.is_empty() {
            if let Some(lines) = file_lines.get_mut(&current_file) {
                lines.push(LineChange {
                    start_line: current_hunk_start,
                    end_line: current_hunk_end,
                    change_type: LineChangeType::Modified,
                });
            }
        }

        // Merge line changes into files
        for file in &mut changed_files {
            if let Some(lines) = file_lines.remove(&file.path) {
                file.changed_lines = lines;
            }
        }

        Ok(DiffAnalysis {
            base_ref: base_ref.to_string(),
            head_ref: head_ref.to_string(),
            changed_files,
            total_additions,
            total_deletions,
            summary,
        })
    }

    /// Get changed lines for a specific file between two refs
    pub fn changed_lines(
        &self,
        file: &str,
        base_ref: &str,
        head_ref: &str,
    ) -> Result<Vec<ChangedLine>> {
        let base_oid = self.resolve_ref(base_ref)?;
        let head_oid = self.resolve_ref(head_ref)?;

        let base_commit = self.inner().find_commit(base_oid)?;
        let head_commit = self.inner().find_commit(head_oid)?;

        let base_tree = base_commit.tree()?;
        let head_tree = head_commit.tree()?;

        let mut opts = DiffOptions::new();
        opts.pathspec(file);

        let diff =
            self.inner()
                .diff_tree_to_tree(Some(&base_tree), Some(&head_tree), Some(&mut opts))?;

        let mut changed_lines = Vec::new();

        diff.print(git2::DiffFormat::Patch, |delta, _hunk, line| {
            if let Some(path) = delta.new_file().path() {
                if path.to_string_lossy() == file {
                    let change_type = match line.origin() {
                        '+' => Some(LineChangeType::Added),
                        '-' => Some(LineChangeType::Deleted),
                        _ => None,
                    };

                    if let Some(ct) = change_type {
                        let line_num = match ct {
                            LineChangeType::Added => line.new_lineno(),
                            LineChangeType::Deleted => line.old_lineno(),
                            _ => None,
                        };

                        if let Some(ln) = line_num {
                            changed_lines.push(ChangedLine {
                                file: file.to_string(),
                                line: ln,
                                change_type: ct,
                                content: std::str::from_utf8(line.content())
                                    .ok()
                                    .map(|s| s.trim_end().to_string()),
                            });
                        }
                    }
                }
            }
            true
        })?;

        Ok(changed_lines)
    }

    /// Parse a git range string (e.g., "HEAD~5..HEAD") into base and head refs
    pub fn parse_range(range: &str) -> Result<(String, String)> {
        if let Some(idx) = range.find("..") {
            let base = range[..idx].to_string();
            let head = range[idx + 2..].to_string();

            // Default empty parts to HEAD
            let base = if base.is_empty() {
                "HEAD".to_string()
            } else {
                base
            };
            let head = if head.is_empty() {
                "HEAD".to_string()
            } else {
                head
            };

            Ok((base, head))
        } else {
            // Single ref - compare with HEAD
            Ok((range.to_string(), "HEAD".to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_range() {
        let (base, head) = GitRepo::parse_range("HEAD~5..HEAD").unwrap();
        assert_eq!(base, "HEAD~5");
        assert_eq!(head, "HEAD");

        let (base, head) = GitRepo::parse_range("main..feature").unwrap();
        assert_eq!(base, "main");
        assert_eq!(head, "feature");

        let (base, head) = GitRepo::parse_range("abc123").unwrap();
        assert_eq!(base, "abc123");
        assert_eq!(head, "HEAD");
    }
}
