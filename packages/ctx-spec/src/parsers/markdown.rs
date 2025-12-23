//! Base markdown parser for extracting sections from spec files.

use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};

/// A section extracted from a markdown document.
#[derive(Debug, Clone)]
pub struct Section {
    /// The heading text
    pub heading: String,
    /// The heading level (1-6)
    pub level: u8,
    /// The content under this heading (before the next same-level or higher heading)
    pub content: String,
    /// Line number where this section starts
    pub start_line: usize,
}

impl Section {
    /// Create a new section.
    pub fn new(heading: String, level: u8, content: String, start_line: usize) -> Self {
        Self {
            heading,
            level,
            content,
            start_line,
        }
    }

    /// Get normalized heading (trimmed, lowercase).
    pub fn normalized_heading(&self) -> String {
        self.heading.trim().to_lowercase()
    }

    /// Check if this section's heading matches (case-insensitive, partial).
    pub fn matches(&self, pattern: &str) -> bool {
        self.normalized_heading().contains(&pattern.to_lowercase())
    }
}

/// Parser for extracting sections from markdown content.
pub struct MarkdownParser {
    content: String,
}

impl MarkdownParser {
    /// Create a new parser with the given markdown content.
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
        }
    }

    /// Parse all sections from the markdown.
    pub fn parse_sections(&self) -> Vec<Section> {
        let mut sections = Vec::new();
        let mut current_heading: Option<(String, u8, usize)> = None;
        let mut current_content = String::new();
        let mut in_heading = false;
        let mut heading_text = String::new();
        let mut current_heading_level: u8 = 0;

        // Track line numbers
        let mut line_number = 1;
        let lines: Vec<&str> = self.content.lines().collect();

        let parser = Parser::new(&self.content);

        for event in parser {
            match event {
                Event::Start(Tag::Heading { level, .. }) => {
                    // Save previous section if any
                    if let Some((heading, level, start_line)) = current_heading.take() {
                        sections.push(Section::new(
                            heading,
                            level,
                            current_content.trim().to_string(),
                            start_line,
                        ));
                        current_content.clear();
                    }

                    in_heading = true;
                    heading_text.clear();
                    current_heading_level = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    };
                }
                Event::End(TagEnd::Heading(_)) => {
                    in_heading = false;
                    // Find the line number for this heading
                    let heading_line = lines
                        .iter()
                        .position(|l| l.contains(&heading_text))
                        .map(|i| i + 1)
                        .unwrap_or(line_number);
                    current_heading =
                        Some((heading_text.clone(), current_heading_level, heading_line));
                }
                Event::Text(text) => {
                    if in_heading {
                        heading_text.push_str(&text);
                    } else if current_heading.is_some() {
                        current_content.push_str(&text);
                    }
                }
                Event::Code(code) => {
                    if in_heading {
                        heading_text.push_str(&code);
                    } else if current_heading.is_some() {
                        current_content.push('`');
                        current_content.push_str(&code);
                        current_content.push('`');
                    }
                }
                Event::SoftBreak | Event::HardBreak => {
                    if !in_heading && current_heading.is_some() {
                        current_content.push('\n');
                    }
                    line_number += 1;
                }
                Event::Start(Tag::Paragraph) => {}
                Event::End(TagEnd::Paragraph) => {
                    if current_heading.is_some() {
                        current_content.push_str("\n\n");
                    }
                }
                Event::Start(Tag::List(_)) => {}
                Event::End(TagEnd::List(_)) => {
                    if current_heading.is_some() {
                        current_content.push('\n');
                    }
                }
                Event::Start(Tag::Item) => {
                    if current_heading.is_some() {
                        current_content.push_str("- ");
                    }
                }
                Event::End(TagEnd::Item) => {
                    if current_heading.is_some() {
                        current_content.push('\n');
                    }
                }
                Event::Start(Tag::Strong) => {
                    if current_heading.is_some() {
                        current_content.push_str("**");
                    }
                }
                Event::End(TagEnd::Strong) => {
                    if current_heading.is_some() {
                        current_content.push_str("**");
                    }
                }
                Event::Start(Tag::Emphasis) => {
                    if current_heading.is_some() {
                        current_content.push('*');
                    }
                }
                Event::End(TagEnd::Emphasis) => {
                    if current_heading.is_some() {
                        current_content.push('*');
                    }
                }
                Event::Start(Tag::CodeBlock(_)) => {
                    if current_heading.is_some() {
                        current_content.push_str("```\n");
                    }
                }
                Event::End(TagEnd::CodeBlock) => {
                    if current_heading.is_some() {
                        current_content.push_str("```\n");
                    }
                }
                _ => {}
            }
        }

        // Don't forget the last section
        if let Some((heading, level, start_line)) = current_heading {
            sections.push(Section::new(
                heading,
                level,
                current_content.trim().to_string(),
                start_line,
            ));
        }

        sections
    }

    /// Find a section by heading (case-insensitive, partial match).
    pub fn find_section(&self, name: &str) -> Option<Section> {
        self.parse_sections()
            .into_iter()
            .find(|s| s.matches(name))
    }

    /// Find sections by heading level.
    pub fn find_sections_by_level(&self, level: u8) -> Vec<Section> {
        self.parse_sections()
            .into_iter()
            .filter(|s| s.level == level)
            .collect()
    }

    /// Get the document title (first H1).
    pub fn title(&self) -> Option<String> {
        self.parse_sections()
            .into_iter()
            .find(|s| s.level == 1)
            .map(|s| s.heading)
    }

    /// Get raw content.
    pub fn content(&self) -> &str {
        &self.content
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_MD: &str = r#"# My Document

This is the intro.

## Purpose

This document describes...

## Requirements

### The system SHALL do X

#### Scenario: Basic case
- **WHEN** something happens
- **THEN** respond appropriately

## Another Section

More content here.
"#;

    #[test]
    fn test_parse_sections() {
        let parser = MarkdownParser::new(SAMPLE_MD);
        let sections = parser.parse_sections();

        assert!(!sections.is_empty());
        assert_eq!(sections[0].heading, "My Document");
        assert_eq!(sections[0].level, 1);
    }

    #[test]
    fn test_find_section() {
        let parser = MarkdownParser::new(SAMPLE_MD);

        let purpose = parser.find_section("Purpose");
        assert!(purpose.is_some());
        assert!(purpose.unwrap().content.contains("describes"));

        let requirements = parser.find_section("Requirements");
        assert!(requirements.is_some());
    }

    #[test]
    fn test_title() {
        let parser = MarkdownParser::new(SAMPLE_MD);
        assert_eq!(parser.title(), Some("My Document".to_string()));
    }

    #[test]
    fn test_case_insensitive_match() {
        let parser = MarkdownParser::new(SAMPLE_MD);
        assert!(parser.find_section("PURPOSE").is_some());
        assert!(parser.find_section("purpose").is_some());
    }
}
