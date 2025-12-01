//! mdbook project structure management
//!
//! Handles creation and manipulation of mdbook-compatible documentation:
//! - book.toml configuration
//! - SUMMARY.md chapter organization
//! - Chapter file management
//!
//! Compatible with mdbook 0.5.x - uses only stable book.toml fields
//! (title, authors, src, build-dir). No deprecated fields are used.

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tokio::fs;

/// Represents a chapter in the mdbook structure
#[derive(Debug, Clone)]
pub struct Chapter {
    pub title: String,
    pub path: PathBuf,
    pub content: String,
    pub children: Vec<Chapter>,
}

impl Chapter {
    pub fn new(title: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            title: title.into(),
            path: path.into(),
            content: String::new(),
            children: Vec::new(),
        }
    }

    pub fn with_content(mut self, content: impl Into<String>) -> Self {
        self.content = content.into();
        self
    }

    pub fn with_children(mut self, children: Vec<Chapter>) -> Self {
        self.children = children;
        self
    }
}

/// Manages an mdbook project structure
pub struct MdbookProject {
    root: PathBuf,
    src_dir: PathBuf,
    chapters: Vec<Chapter>,
    title: String,
    authors: Vec<String>,
}

impl MdbookProject {
    /// Initialize or load an existing mdbook project
    pub async fn new(path: impl AsRef<Path>) -> Result<Self> {
        let root = path.as_ref().to_path_buf();
        let src_dir = root.join("src");

        let mut project = Self {
            root: root.clone(),
            src_dir,
            chapters: Vec::new(),
            title: String::new(),
            authors: Vec::new(),
        };

        if root.join("book.toml").exists() {
            project.load_existing().await?;
        }

        Ok(project)
    }

    /// Load existing mdbook structure
    async fn load_existing(&mut self) -> Result<()> {
        let book_toml = fs::read_to_string(self.root.join("book.toml"))
            .await
            .context("Failed to read book.toml")?;

        for line in book_toml.lines() {
            let line = line.trim();
            if line.starts_with("title") {
                if let Some(value) = extract_toml_string(line) {
                    self.title = value;
                }
            } else if line.starts_with("authors") {
                if let Some(value) = extract_toml_array(line) {
                    self.authors = value;
                }
            }
        }

        if self.src_dir.join("SUMMARY.md").exists() {
            self.chapters = self.parse_summary().await?;
        }

        Ok(())
    }

    /// Parse SUMMARY.md to extract chapter structure
    async fn parse_summary(&self) -> Result<Vec<Chapter>> {
        let summary_path = self.src_dir.join("SUMMARY.md");
        let content = fs::read_to_string(&summary_path)
            .await
            .context("Failed to read SUMMARY.md")?;

        let mut chapters = Vec::new();
        let mut current_chapter: Option<Chapter> = None;

        for line in content.lines() {
            let trimmed = line.trim();

            if let Some((title, path)) = parse_summary_link(trimmed) {
                if let Some(ch) = current_chapter.take() {
                    chapters.push(ch);
                }
                current_chapter = Some(Chapter::new(title, path));
            } else if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
                if let Some((title, path)) = parse_summary_link(&trimmed[2..]) {
                    if line.starts_with("  ") || line.starts_with("\t") {
                        if let Some(ref mut parent) = current_chapter {
                            parent.children.push(Chapter::new(title, path));
                        }
                    } else {
                        if let Some(ch) = current_chapter.take() {
                            chapters.push(ch);
                        }
                        current_chapter = Some(Chapter::new(title, path));
                    }
                }
            }
        }

        if let Some(ch) = current_chapter {
            chapters.push(ch);
        }

        Ok(chapters)
    }

    /// Create the initial mdbook scaffold
    pub async fn create_scaffold(&mut self, title: &str, authors: &[String]) -> Result<()> {
        self.title = title.to_string();
        self.authors = authors.to_vec();

        fs::create_dir_all(&self.src_dir)
            .await
            .context("Failed to create src directory")?;

        let book_toml = format!(
            r#"[book]
title = "{}"
authors = [{}]
language = "en"

[build]
build-dir = "book"
"#,
            self.title,
            self.authors
                .iter()
                .map(|a| format!("\"{}\"", a))
                .collect::<Vec<_>>()
                .join(", ")
        );

        fs::write(self.root.join("book.toml"), book_toml)
            .await
            .context("Failed to write book.toml")?;

        let readme_content = format!("# {}\n\nWelcome to the documentation.", self.title);
        fs::write(self.src_dir.join("README.md"), readme_content)
            .await
            .context("Failed to write README.md")?;

        self.chapters = vec![Chapter::new("Introduction", "README.md")];
        self.update_summary().await?;

        Ok(())
    }

    /// Get the list of existing chapters
    pub fn get_chapters(&self) -> &[Chapter] {
        &self.chapters
    }

    /// Check if a chapter exists by path
    pub fn has_chapter(&self, path: &str) -> bool {
        self.find_chapter(path).is_some()
    }

    /// Find a chapter by path
    pub fn find_chapter(&self, path: &str) -> Option<&Chapter> {
        fn find_recursive<'a>(chapters: &'a [Chapter], path: &str) -> Option<&'a Chapter> {
            for ch in chapters {
                if ch.path.to_string_lossy() == path {
                    return Some(ch);
                }
                if let Some(found) = find_recursive(&ch.children, path) {
                    return Some(found);
                }
            }
            None
        }
        find_recursive(&self.chapters, path)
    }

    /// Add a new chapter to the book
    pub async fn add_chapter(&mut self, title: &str, path: &str, content: &str) -> Result<()> {
        let chapter_path = self.src_dir.join(path);

        if let Some(parent) = chapter_path.parent() {
            fs::create_dir_all(parent)
                .await
                .context("Failed to create chapter directory")?;
        }

        fs::write(&chapter_path, content)
            .await
            .context("Failed to write chapter file")?;

        self.chapters
            .push(Chapter::new(title, path).with_content(content.to_string()));
        self.update_summary().await?;

        Ok(())
    }

    /// Update an existing chapter's content
    pub async fn update_chapter(&mut self, path: &str, content: &str) -> Result<()> {
        let chapter_path = self.src_dir.join(path);

        fs::write(&chapter_path, content)
            .await
            .context("Failed to update chapter file")?;

        fn update_recursive(chapters: &mut [Chapter], path: &str, content: &str) -> bool {
            for ch in chapters {
                if ch.path.to_string_lossy() == path {
                    ch.content = content.to_string();
                    return true;
                }
                if update_recursive(&mut ch.children, path, content) {
                    return true;
                }
            }
            false
        }

        update_recursive(&mut self.chapters, path, content);
        Ok(())
    }

    /// Read the current content of a chapter
    pub async fn read_chapter(&self, path: &str) -> Result<String> {
        let chapter_path = self.src_dir.join(path);
        fs::read_to_string(&chapter_path)
            .await
            .context("Failed to read chapter file")
    }

    /// Regenerate SUMMARY.md based on current chapter structure
    pub async fn update_summary(&self) -> Result<()> {
        let mut summary = String::from("# Summary\n\n");

        fn render_chapters(chapters: &[Chapter], indent: usize) -> String {
            let mut output = String::new();
            let prefix = "  ".repeat(indent);

            for ch in chapters {
                output.push_str(&format!(
                    "{}- [{}]({})\n",
                    prefix,
                    ch.title,
                    ch.path.display()
                ));
                if !ch.children.is_empty() {
                    output.push_str(&render_chapters(&ch.children, indent + 1));
                }
            }
            output
        }

        summary.push_str(&render_chapters(&self.chapters, 0));

        fs::write(self.src_dir.join("SUMMARY.md"), summary)
            .await
            .context("Failed to write SUMMARY.md")?;

        Ok(())
    }

    /// Get the root path of the mdbook project
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Get the src directory path
    pub fn src_dir(&self) -> &Path {
        &self.src_dir
    }

    /// Get all chapter paths as a map for quick lookup
    pub fn chapter_paths(&self) -> HashMap<String, String> {
        let mut paths = HashMap::new();

        fn collect_paths(chapters: &[Chapter], map: &mut HashMap<String, String>) {
            for ch in chapters {
                map.insert(ch.path.to_string_lossy().to_string(), ch.title.clone());
                collect_paths(&ch.children, map);
            }
        }

        collect_paths(&self.chapters, &mut paths);
        paths
    }

    /// Check if this is an existing mdbook project
    pub fn exists(&self) -> bool {
        self.root.join("book.toml").exists()
    }
}

/// Extract a string value from a TOML line like `title = "value"`
fn extract_toml_string(line: &str) -> Option<String> {
    let parts: Vec<&str> = line.splitn(2, '=').collect();
    if parts.len() == 2 {
        let value = parts[1].trim().trim_matches('"');
        Some(value.to_string())
    } else {
        None
    }
}

/// Extract an array from a TOML line like `authors = ["name1", "name2"]`
fn extract_toml_array(line: &str) -> Option<Vec<String>> {
    let parts: Vec<&str> = line.splitn(2, '=').collect();
    if parts.len() == 2 {
        let value = parts[1].trim();
        if value.starts_with('[') && value.ends_with(']') {
            let inner = &value[1..value.len() - 1];
            let items: Vec<String> = inner
                .split(',')
                .map(|s| s.trim().trim_matches('"').to_string())
                .filter(|s| !s.is_empty())
                .collect();
            return Some(items);
        }
    }
    None
}

/// Parse a markdown link from SUMMARY.md format: `[Title](path.md)`
fn parse_summary_link(text: &str) -> Option<(String, String)> {
    let text = text.trim();
    if !text.starts_with('[') {
        return None;
    }

    let title_end = text.find(']')?;
    let title = &text[1..title_end];

    let path_start = text[title_end..].find('(')? + title_end + 1;
    let path_end = text[path_start..].find(')')? + path_start;
    let path = &text[path_start..path_end];

    Some((title.to_string(), path.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_summary_link() {
        assert_eq!(
            parse_summary_link("[Introduction](README.md)"),
            Some(("Introduction".to_string(), "README.md".to_string()))
        );

        assert_eq!(
            parse_summary_link("- [Getting Started](getting-started.md)"),
            None // The dash prefix is handled separately
        );

        assert_eq!(
            parse_summary_link("[API Reference](api/index.md)"),
            Some((
                "API Reference".to_string(),
                "api/index.md".to_string()
            ))
        );
    }

    #[test]
    fn test_extract_toml_string() {
        assert_eq!(
            extract_toml_string("title = \"My Book\""),
            Some("My Book".to_string())
        );
    }

    #[test]
    fn test_extract_toml_array() {
        assert_eq!(
            extract_toml_array("authors = [\"Alice\", \"Bob\"]"),
            Some(vec!["Alice".to_string(), "Bob".to_string()])
        );
    }
}
