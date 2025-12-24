//! @ai comment parsing for agent
//!
//! Detects and parses AI instruction comments in source files.

use regex::Regex;
use std::path::Path;

/// An @ai comment found in source code
#[derive(Debug, Clone)]
pub struct AiComment {
    /// Line number where the comment was found (1-indexed)
    pub line_number: usize,
    /// The instruction text after @ai
    pub instruction: String,
    /// The full line containing the comment
    pub full_line: String,
    /// Start byte offset in the file
    pub start_offset: usize,
    /// End byte offset in the file (end of line)
    pub end_offset: usize,
}

/// Parser for @ai comments in source files
pub struct CommentParser {
    // Patterns for different comment styles
    patterns: Vec<Regex>,
}

impl Default for CommentParser {
    fn default() -> Self {
        Self::new()
    }
}

impl CommentParser {
    /// Create a new comment parser
    pub fn new() -> Self {
        // Patterns for @ai in various comment styles
        let patterns = vec![
            // // @ai instruction (C-style)
            Regex::new(r"^\s*//\s*@ai\s+(.+)$").unwrap(),
            // # @ai instruction (Python/Shell)
            Regex::new(r"^\s*#\s*@ai\s+(.+)$").unwrap(),
            // -- @ai instruction (SQL/Lua)
            Regex::new(r"^\s*--\s*@ai\s+(.+)$").unwrap(),
            // /* @ai instruction */ (C-style block)
            Regex::new(r"^\s*/\*\s*@ai\s+(.+?)\s*\*/$").unwrap(),
            // <!-- @ai instruction --> (HTML)
            Regex::new(r"^\s*<!--\s*@ai\s+(.+?)\s*-->$").unwrap(),
        ];

        Self { patterns }
    }

    /// Parse a file and extract all @ai comments
    pub fn parse_file(&self, content: &str) -> Vec<AiComment> {
        let mut comments = Vec::new();
        let mut offset = 0;

        for (line_idx, line) in content.lines().enumerate() {
            let line_number = line_idx + 1;
            let line_start = offset;
            let line_end = offset + line.len();

            for pattern in &self.patterns {
                if let Some(captures) = pattern.captures(line) {
                    if let Some(instruction_match) = captures.get(1) {
                        comments.push(AiComment {
                            line_number,
                            instruction: instruction_match.as_str().trim().to_string(),
                            full_line: line.to_string(),
                            start_offset: line_start,
                            end_offset: line_end,
                        });
                        break; // Only match one pattern per line
                    }
                }
            }

            // Account for newline character
            offset = line_end + 1;
        }

        comments
    }

    /// Remove @ai comments from file content after processing
    pub fn remove_comments(&self, content: &str, comments: &[AiComment]) -> String {
        if comments.is_empty() {
            return content.to_string();
        }

        // Get line numbers to remove
        let lines_to_remove: std::collections::HashSet<usize> =
            comments.iter().map(|c| c.line_number).collect();

        // Filter out lines with @ai comments
        content
            .lines()
            .enumerate()
            .filter_map(|(idx, line)| {
                if lines_to_remove.contains(&(idx + 1)) {
                    None
                } else {
                    Some(line)
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Check if a file contains any @ai comments
    pub fn has_ai_comments(&self, content: &str) -> bool {
        for line in content.lines() {
            for pattern in &self.patterns {
                if pattern.is_match(line) {
                    return true;
                }
            }
        }
        false
    }

    /// Batch multiple @ai comments into a single instruction
    pub fn batch_instructions(comments: &[AiComment]) -> String {
        if comments.len() == 1 {
            return comments[0].instruction.clone();
        }

        comments
            .iter()
            .enumerate()
            .map(|(i, c)| format!("{}. {} (line {})", i + 1, c.instruction, c.line_number))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Get the comment style for a file based on its extension
pub fn get_comment_style(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("rs") | Some("c") | Some("cpp") | Some("h") | Some("hpp") | Some("java")
        | Some("js") | Some("jsx") | Some("ts") | Some("tsx") | Some("go") | Some("swift") => "//",
        Some("py") | Some("rb") | Some("sh") | Some("bash") | Some("zsh") | Some("yml")
        | Some("yaml") | Some("toml") => "#",
        Some("sql") | Some("lua") => "--",
        Some("html") | Some("xml") | Some("md") | Some("mdx") => "<!--",
        _ => "//", // Default to C-style
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_rust_comments() {
        let parser = CommentParser::new();
        let content = r#"
fn main() {
    // @ai add error handling
    let x = 42;
}
"#;

        let comments = parser.parse_file(content);
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].instruction, "add error handling");
        assert_eq!(comments[0].line_number, 3);
    }

    #[test]
    fn test_parse_python_comments() {
        let parser = CommentParser::new();
        let content = r#"
def main():
    # @ai add type hints
    x = 42
"#;

        let comments = parser.parse_file(content);
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].instruction, "add type hints");
    }

    #[test]
    fn test_parse_sql_comments() {
        let parser = CommentParser::new();
        let content = "-- @ai optimize this query\nSELECT * FROM users;";

        let comments = parser.parse_file(content);
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].instruction, "optimize this query");
    }

    #[test]
    fn test_multiple_comments() {
        let parser = CommentParser::new();
        let content = r#"
// @ai refactor this function
fn foo() {
    // @ai add error handling here
    do_thing();
}
"#;

        let comments = parser.parse_file(content);
        assert_eq!(comments.len(), 2);
    }

    #[test]
    fn test_remove_comments() {
        let parser = CommentParser::new();
        let content = "fn main() {\n    // @ai do something\n    let x = 1;\n}";
        let comments = parser.parse_file(content);

        let result = parser.remove_comments(content, &comments);
        assert!(!result.contains("@ai"));
        assert!(result.contains("let x = 1"));
    }

    #[test]
    fn test_batch_instructions() {
        let comments = vec![
            AiComment {
                line_number: 5,
                instruction: "add error handling".to_string(),
                full_line: "// @ai add error handling".to_string(),
                start_offset: 0,
                end_offset: 0,
            },
            AiComment {
                line_number: 10,
                instruction: "add logging".to_string(),
                full_line: "// @ai add logging".to_string(),
                start_offset: 0,
                end_offset: 0,
            },
        ];

        let batched = CommentParser::batch_instructions(&comments);
        assert!(batched.contains("1."));
        assert!(batched.contains("2."));
        assert!(batched.contains("line 5"));
        assert!(batched.contains("line 10"));
    }
}
