//! Probe search wrapper - lexical BM25 search and AST pattern matching
//!
//! This module provides a high-level interface to the probe CLI for:
//! - Lexical (BM25) search for keyword-based code search
//! - AST pattern matching using tree-sitter queries

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::process::Command;

use super::probe_binary;

/// A lexical search result from probe
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeSearchResult {
    pub file: String,
    pub lines: String,
    pub node_type: Option<String>,
    pub code: String,
    pub score: f64,
    pub rank: usize,
}

/// An AST pattern match result from probe
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeAstMatch {
    pub file: String,
    pub lines: String,
    pub pattern: String,
    pub code: String,
    pub captures: Vec<ProbeCapture>,
}

/// A capture from an AST pattern match
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeCapture {
    pub name: String,
    pub text: String,
}

/// Probe search engine for lexical and AST queries
#[derive(Debug, Clone)]
pub struct ProbeSearch {
    root_path: PathBuf,
    probe_path: Option<PathBuf>,
}

impl ProbeSearch {
    /// Create a new probe search instance for the given root path
    pub fn new(root_path: impl AsRef<Path>) -> Self {
        let probe_path = probe_binary::get_probe_path().cloned();
        Self {
            root_path: root_path.as_ref().to_path_buf(),
            probe_path,
        }
    }

    /// Check if probe is available
    pub fn is_available(&self) -> bool {
        self.probe_path.is_some()
    }

    /// Get the probe version if available
    pub fn version(&self) -> Option<String> {
        probe_binary::get_probe_version()
    }

    /// Perform a lexical (BM25) search
    ///
    /// # Arguments
    /// * `query` - The search query
    /// * `limit` - Maximum number of results (default: 10)
    /// * `file_pattern` - Optional file pattern filter (e.g., "*.rs")
    pub async fn lexical_search(
        &self,
        query: &str,
        limit: usize,
        file_pattern: Option<&str>,
    ) -> Result<Vec<ProbeSearchResult>> {
        let probe_path = self
            .probe_path
            .as_ref()
            .context("Probe binary not available")?;

        let mut cmd = Command::new(probe_path);
        cmd.arg("search")
            .arg(query)
            .arg("--path")
            .arg(&self.root_path)
            .arg("--limit")
            .arg(limit.to_string())
            .arg("--format")
            .arg("json")
            .current_dir(&self.root_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if let Some(pattern) = file_pattern {
            cmd.arg("--files-only").arg(pattern);
        }

        let output = cmd
            .output()
            .await
            .context("Failed to execute probe search")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("No results found") || output.stdout.is_empty() {
                return Ok(vec![]);
            }
            anyhow::bail!("Probe search failed: {}", stderr);
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        if stdout.trim().is_empty() {
            return Ok(vec![]);
        }

        let results: Vec<ProbeSearchResult> =
            serde_json::from_str(&stdout).context("Failed to parse probe search results")?;

        Ok(results)
    }

    /// Perform an AST pattern query
    ///
    /// # Arguments
    /// * `pattern` - The tree-sitter query pattern
    /// * `language` - The language to search (e.g., "rust", "python", "typescript")
    /// * `limit` - Maximum number of results (default: 10)
    pub async fn ast_query(
        &self,
        pattern: &str,
        language: &str,
        limit: usize,
    ) -> Result<Vec<ProbeAstMatch>> {
        let probe_path = self
            .probe_path
            .as_ref()
            .context("Probe binary not available")?;

        let output = Command::new(probe_path)
            .arg("query")
            .arg(pattern)
            .arg("--path")
            .arg(&self.root_path)
            .arg("--language")
            .arg(language)
            .arg("--limit")
            .arg(limit.to_string())
            .arg("--format")
            .arg("json")
            .current_dir(&self.root_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await
            .context("Failed to execute probe query")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("No matches found") || output.stdout.is_empty() {
                return Ok(vec![]);
            }
            anyhow::bail!("Probe query failed: {}", stderr);
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        if stdout.trim().is_empty() {
            return Ok(vec![]);
        }

        let results: Vec<ProbeAstMatch> =
            serde_json::from_str(&stdout).context("Failed to parse probe query results")?;

        Ok(results)
    }

    /// Find all function definitions matching a name pattern
    ///
    /// This is a convenience method that constructs the appropriate AST query
    pub async fn find_functions(
        &self,
        name_pattern: &str,
        language: &str,
        limit: usize,
    ) -> Result<Vec<ProbeAstMatch>> {
        let pattern = match language {
            "rust" => format!(
                r#"(function_item name: (identifier) @name (#match? @name "{}")) @func"#,
                name_pattern
            ),
            "python" => format!(
                r#"(function_definition name: (identifier) @name (#match? @name "{}")) @func"#,
                name_pattern
            ),
            "typescript" | "javascript" => format!(
                r#"(function_declaration name: (identifier) @name (#match? @name "{}")) @func"#,
                name_pattern
            ),
            "go" => format!(
                r#"(function_declaration name: (identifier) @name (#match? @name "{}")) @func"#,
                name_pattern
            ),
            _ => {
                anyhow::bail!("Unsupported language for function search: {}", language);
            }
        };

        self.ast_query(&pattern, language, limit).await
    }

    /// Find all struct/class definitions matching a name pattern
    pub async fn find_types(
        &self,
        name_pattern: &str,
        language: &str,
        limit: usize,
    ) -> Result<Vec<ProbeAstMatch>> {
        let pattern = match language {
            "rust" => format!(
                r#"[
                    (struct_item name: (type_identifier) @name (#match? @name "{}"))
                    (enum_item name: (type_identifier) @name (#match? @name "{}"))
                    (type_item name: (type_identifier) @name (#match? @name "{}"))
                ] @type"#,
                name_pattern, name_pattern, name_pattern
            ),
            "python" => format!(
                r#"(class_definition name: (identifier) @name (#match? @name "{}")) @type"#,
                name_pattern
            ),
            "typescript" | "javascript" => format!(
                r#"[
                    (class_declaration name: (identifier) @name (#match? @name "{}"))
                    (interface_declaration name: (identifier) @name (#match? @name "{}"))
                    (type_alias_declaration name: (type_identifier) @name (#match? @name "{}"))
                ] @type"#,
                name_pattern, name_pattern, name_pattern
            ),
            "go" => format!(
                r#"(type_declaration (type_spec name: (type_identifier) @name (#match? @name "{}"))) @type"#,
                name_pattern
            ),
            _ => {
                anyhow::bail!("Unsupported language for type search: {}", language);
            }
        };

        self.ast_query(&pattern, language, limit).await
    }

    /// Find all call expressions matching a function name pattern
    pub async fn find_calls(
        &self,
        function_pattern: &str,
        language: &str,
        limit: usize,
    ) -> Result<Vec<ProbeAstMatch>> {
        let pattern = match language {
            "rust" => format!(
                r#"(call_expression function: (identifier) @name (#match? @name "{}")) @call"#,
                function_pattern
            ),
            "python" => format!(
                r#"(call function: (identifier) @name (#match? @name "{}")) @call"#,
                function_pattern
            ),
            "typescript" | "javascript" => format!(
                r#"(call_expression function: (identifier) @name (#match? @name "{}")) @call"#,
                function_pattern
            ),
            "go" => format!(
                r#"(call_expression function: (identifier) @name (#match? @name "{}")) @call"#,
                function_pattern
            ),
            _ => {
                anyhow::bail!("Unsupported language for call search: {}", language);
            }
        };

        self.ast_query(&pattern, language, limit).await
    }
}

/// Convert probe search results to the standard SearchResult format
impl ProbeSearchResult {
    pub fn to_search_result(&self) -> super::SearchResult {
        let (start_line, end_line) = parse_line_range(&self.lines);

        super::SearchResult {
            file_path: self.file.clone(),
            start_line,
            end_line,
            language: detect_language_from_path(&self.file),
            content: self.code.clone(),
            score: self.score as f32,
            content_type: Some("code".to_string()),
            symbol_scope: None,
            scope_kind: self.node_type.clone(),
            match_reason: Some(format!("BM25 lexical match (rank {})", self.rank)),
            image_path: None,
        }
    }
}

impl ProbeAstMatch {
    pub fn to_search_result(&self, score: f32) -> super::SearchResult {
        let (start_line, end_line) = parse_line_range(&self.lines);

        super::SearchResult {
            file_path: self.file.clone(),
            start_line,
            end_line,
            language: detect_language_from_path(&self.file),
            content: self.code.clone(),
            score,
            content_type: Some("code".to_string()),
            symbol_scope: self.captures.first().map(|c| c.text.clone()),
            scope_kind: Some("ast_match".to_string()),
            match_reason: Some(format!("AST pattern: {}", self.pattern)),
            image_path: None,
        }
    }
}

fn parse_line_range(lines: &str) -> (u32, u32) {
    if let Some((start, end)) = lines.split_once('-') {
        let start: u32 = start.parse().unwrap_or(1);
        let end: u32 = end.parse().unwrap_or(start);
        (start, end)
    } else {
        let line: u32 = lines.parse().unwrap_or(1);
        (line, line)
    }
}

fn detect_language_from_path(path: &str) -> Option<String> {
    let ext = Path::new(path).extension()?.to_str()?;
    let lang = match ext {
        "rs" => "rust",
        "py" => "python",
        "ts" => "typescript",
        "tsx" => "typescript",
        "js" => "javascript",
        "jsx" => "javascript",
        "go" => "go",
        "java" => "java",
        "c" | "h" => "c",
        "cpp" | "hpp" | "cc" | "cxx" => "cpp",
        "rb" => "ruby",
        "php" => "php",
        "swift" => "swift",
        "kt" | "kts" => "kotlin",
        "scala" => "scala",
        "cs" => "csharp",
        "lua" => "lua",
        "sh" | "bash" => "bash",
        "md" => "markdown",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "json" => "json",
        _ => return None,
    };
    Some(lang.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_line_range_single() {
        assert_eq!(parse_line_range("42"), (42, 42));
    }

    #[test]
    fn test_parse_line_range_range() {
        assert_eq!(parse_line_range("10-25"), (10, 25));
    }

    #[test]
    fn test_detect_language() {
        assert_eq!(detect_language_from_path("src/main.rs"), Some("rust".to_string()));
        assert_eq!(detect_language_from_path("app.py"), Some("python".to_string()));
        assert_eq!(detect_language_from_path("index.ts"), Some("typescript".to_string()));
        assert_eq!(detect_language_from_path("unknown.xyz"), None);
    }

    #[test]
    fn test_probe_search_new() {
        let search = ProbeSearch::new("/tmp/test");
        assert_eq!(search.root_path, PathBuf::from("/tmp/test"));
    }

    #[tokio::test]
    async fn test_lexical_search_no_probe() {
        let mut search = ProbeSearch::new("/tmp/test");
        search.probe_path = None;

        let result = search.lexical_search("test", 10, None).await;
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("not available"));
    }
}
