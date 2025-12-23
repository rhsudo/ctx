//! Parser for extracting delta operations from change spec files.

use regex::Regex;

use crate::spec::schema::{Delta, Requirement, Scenario};

/// Parser for delta operations in change spec files.
pub struct DeltaParser;

impl DeltaParser {
    /// Parse deltas from a spec file within a change directory.
    ///
    /// Looks for sections like:
    /// - ## ADDED Requirements
    /// - ## MODIFIED Requirements
    /// - ## REMOVED Requirements
    /// - ## RENAMED Requirements
    pub fn parse(spec_name: &str, content: &str) -> Vec<Delta> {
        let mut deltas = Vec::new();

        // Parse ADDED requirements
        if let Some(added_content) = Self::extract_section(content, "ADDED") {
            let requirements = Self::parse_requirements(&added_content);
            if !requirements.is_empty() {
                deltas.push(Delta::added(spec_name, requirements));
            }
        }

        // Parse MODIFIED requirements
        if let Some(modified_content) = Self::extract_section(content, "MODIFIED") {
            let requirements = Self::parse_requirements(&modified_content);
            if !requirements.is_empty() {
                deltas.push(Delta::modified(spec_name, requirements));
            }
        }

        // Parse REMOVED requirements
        if let Some(removed_content) = Self::extract_section(content, "REMOVED") {
            let removed_refs = Self::parse_removed_refs(&removed_content);
            for ref_text in removed_refs {
                deltas.push(Delta::removed(spec_name, ref_text));
            }
        }

        // Parse RENAMED requirements
        if let Some(renamed_content) = Self::extract_section(content, "RENAMED") {
            let renames = Self::parse_renames(&renamed_content);
            for (from, to) in renames {
                deltas.push(Delta::renamed(spec_name, from, to));
            }
        }

        deltas
    }

    /// Extract content from a section by operation type.
    fn extract_section(content: &str, operation: &str) -> Option<String> {
        // Look for "## ADDED Requirements" or similar
        // Need to use (?m) for multiline mode with ^ matching line starts
        // Use a simple approach: find the header, then extract until next ## or end
        let header_pattern = format!(r"(?im)^##\s+{}\s+Requirements?", operation);
        let header_re = Regex::new(&header_pattern).ok()?;

        let header_match = header_re.find(content)?;
        let content_start = header_match.end();

        // Find the next ## heading or end of string
        let remaining = &content[content_start..];
        let next_section = Regex::new(r"(?m)^##\s+").ok()?
            .find(remaining)
            .map(|m| m.start())
            .unwrap_or(remaining.len());

        let section_content = remaining[..next_section].trim().to_string();
        if section_content.is_empty() {
            None
        } else {
            Some(section_content)
        }
    }

    /// Parse requirements from section content.
    fn parse_requirements(content: &str) -> Vec<Requirement> {
        let mut requirements = Vec::new();

        // Look for H3 headings that are requirements
        let h3_pattern = Regex::new(r"(?m)^###\s+(.+)$").unwrap();
        let matches: Vec<_> = h3_pattern.find_iter(content).collect();

        for (i, m) in matches.iter().enumerate() {
            let heading_text = h3_pattern
                .captures(&content[m.start()..m.end()])
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().trim().to_string())
                .unwrap_or_default();

            // Get content until next H3 or end
            let content_start = m.end();
            let content_end = if i + 1 < matches.len() {
                matches[i + 1].start()
            } else {
                content.len()
            };

            let section_content = &content[content_start..content_end];
            let scenarios = Self::extract_scenarios(section_content);

            requirements.push(Requirement::new(heading_text, scenarios));
        }

        requirements
    }

    /// Extract scenarios from section content.
    fn extract_scenarios(content: &str) -> Vec<Scenario> {
        let mut scenarios = Vec::new();

        // Look for H4 headings or direct WHEN/THEN patterns
        let h4_pattern = Regex::new(r"(?m)^####\s+(?:Scenario:?\s*)?(.*)$").unwrap();
        let matches: Vec<_> = h4_pattern.find_iter(content).collect();

        if !matches.is_empty() {
            for (i, m) in matches.iter().enumerate() {
                let title = h4_pattern
                    .captures(&content[m.start()..m.end()])
                    .and_then(|c| c.get(1))
                    .map(|m| m.as_str().trim().to_string())
                    .filter(|s| !s.is_empty());

                let content_start = m.end();
                let content_end = if i + 1 < matches.len() {
                    matches[i + 1].start()
                } else {
                    content.len()
                };

                let raw_text = content[content_start..content_end].trim().to_string();

                if !raw_text.is_empty() {
                    if let Some(t) = title {
                        scenarios.push(Scenario::with_title(t, raw_text));
                    } else {
                        scenarios.push(Scenario::new(raw_text));
                    }
                }
            }
        } else {
            // Look for direct WHEN/THEN patterns
            let raw_text = Self::extract_when_then(content);
            if !raw_text.is_empty() {
                scenarios.push(Scenario::new(raw_text));
            }
        }

        scenarios
    }

    /// Extract WHEN/THEN block.
    fn extract_when_then(content: &str) -> String {
        let mut lines = Vec::new();
        let mut in_block = false;

        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.contains("**WHEN**") || trimmed.contains("**GIVEN**") {
                in_block = true;
            }
            if in_block {
                if trimmed.is_empty() && !lines.is_empty() {
                    break;
                }
                lines.push(line.to_string());
            }
        }

        lines.join("\n").trim().to_string()
    }

    /// Parse removed requirement references.
    fn parse_removed_refs(content: &str) -> Vec<String> {
        let mut refs = Vec::new();

        // Look for list items or standalone requirement references
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('-') || trimmed.starts_with('*') {
                let ref_text = trimmed
                    .trim_start_matches(['-', '*'])
                    .trim()
                    .to_string();
                if !ref_text.is_empty() {
                    refs.push(ref_text);
                }
            }
        }

        refs
    }

    /// Parse renamed requirement mappings.
    fn parse_renames(content: &str) -> Vec<(String, String)> {
        let mut renames = Vec::new();

        // Look for "FROM: ... TO: ..." patterns
        let rename_pattern =
            Regex::new(r"(?mi)FROM:\s*(.+?)\s*(?:TO:|->)\s*(.+?)(?:\n|$)").unwrap();

        for cap in rename_pattern.captures_iter(content) {
            if let (Some(from), Some(to)) = (cap.get(1), cap.get(2)) {
                renames.push((from.as_str().trim().to_string(), to.as_str().trim().to_string()));
            }
        }

        renames
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::schema::DeltaOperation;

    const SAMPLE_DELTA_SPEC: &str = r#"# cli

## ADDED Requirements

### The system SHALL provide a new feature

#### Scenario: Basic usage
- **WHEN** user runs the command
- **THEN** system responds

## REMOVED Requirements

- The old feature that is being deprecated

## RENAMED Requirements

FROM: Old requirement name
TO: New requirement name
"#;

    #[test]
    fn test_parse_added_deltas() {
        let deltas = DeltaParser::parse("cli", SAMPLE_DELTA_SPEC);

        let added: Vec<_> = deltas
            .iter()
            .filter(|d| d.operation == DeltaOperation::Added)
            .collect();

        assert_eq!(added.len(), 1);
        assert_eq!(added[0].requirements.len(), 1);
        assert!(added[0].requirements[0].text.contains("new feature"));
    }

    #[test]
    fn test_parse_removed_deltas() {
        let deltas = DeltaParser::parse("cli", SAMPLE_DELTA_SPEC);

        let removed: Vec<_> = deltas
            .iter()
            .filter(|d| d.operation == DeltaOperation::Removed)
            .collect();

        assert_eq!(removed.len(), 1);
        assert!(removed[0].removed_ref.as_ref().unwrap().contains("old feature"));
    }

    #[test]
    fn test_parse_renamed_deltas() {
        let deltas = DeltaParser::parse("cli", SAMPLE_DELTA_SPEC);

        let renamed: Vec<_> = deltas
            .iter()
            .filter(|d| d.operation == DeltaOperation::Renamed)
            .collect();

        assert_eq!(renamed.len(), 1);
        assert_eq!(renamed[0].from.as_ref().unwrap(), "Old requirement name");
        assert_eq!(renamed[0].to.as_ref().unwrap(), "New requirement name");
    }
}
