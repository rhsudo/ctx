//! Parser for extracting requirements from markdown sections.

use regex::Regex;

use crate::spec::schema::{Requirement, Scenario};

/// Parser for extracting requirements from markdown content.
pub struct RequirementBlockParser;

impl RequirementBlockParser {
    /// Parse requirements from markdown content.
    ///
    /// Looks for patterns like:
    /// - "The system SHALL..." followed by scenarios
    /// - H3 headings that contain requirement text
    pub fn parse(content: &str) -> Vec<Requirement> {
        let mut requirements = Vec::new();

        // Strategy: Split by H3 headings that look like requirements
        let h3_pattern = Regex::new(r"(?m)^###\s+(.+)$").unwrap();

        let matches: Vec<_> = h3_pattern.find_iter(content).collect();

        for (i, m) in matches.iter().enumerate() {
            let heading_text = h3_pattern
                .captures(&content[m.start()..m.end()])
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().trim().to_string())
                .unwrap_or_default();

            // Check if this looks like a requirement (contains SHALL/MUST/SHOULD)
            if Self::is_requirement_heading(&heading_text) {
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
        }

        // Also look for inline requirements (not in H3 headings)
        if requirements.is_empty() {
            requirements = Self::parse_inline_requirements(content);
        }

        requirements
    }

    /// Check if a heading looks like a requirement.
    fn is_requirement_heading(heading: &str) -> bool {
        let upper = heading.to_uppercase();
        upper.contains("SHALL") || upper.contains("MUST") || upper.contains("SHOULD")
    }

    /// Extract scenarios from section content.
    fn extract_scenarios(content: &str) -> Vec<Scenario> {
        let mut scenarios = Vec::new();

        // Look for H4 "Scenario:" headings
        let h4_pattern = Regex::new(r"(?m)^####\s+(?:Scenario:?\s*)?(.+)$").unwrap();
        let matches: Vec<_> = h4_pattern.find_iter(content).collect();

        if !matches.is_empty() {
            for (i, m) in matches.iter().enumerate() {
                let title = h4_pattern
                    .captures(&content[m.start()..m.end()])
                    .and_then(|c| c.get(1))
                    .map(|m| m.as_str().trim().to_string());

                let content_start = m.end();
                let content_end = if i + 1 < matches.len() {
                    matches[i + 1].start()
                } else {
                    content.len()
                };

                let scenario_content = content[content_start..content_end].trim().to_string();

                if !scenario_content.is_empty() {
                    if let Some(t) = title {
                        scenarios.push(Scenario::with_title(t, scenario_content));
                    } else {
                        scenarios.push(Scenario::new(scenario_content));
                    }
                }
            }
        } else {
            // No H4 headings, look for WHEN/THEN patterns directly
            let scenario_content = Self::extract_when_then_block(content);
            if !scenario_content.is_empty() {
                scenarios.push(Scenario::new(scenario_content));
            }
        }

        scenarios
    }

    /// Extract WHEN/THEN block from content.
    fn extract_when_then_block(content: &str) -> String {
        let mut lines = Vec::new();
        let mut in_scenario = false;

        for line in content.lines() {
            let trimmed = line.trim();

            // Check for WHEN/THEN patterns
            if trimmed.contains("**WHEN**") || trimmed.contains("**GIVEN**") {
                in_scenario = true;
            }

            if in_scenario {
                lines.push(line.to_string());

                // End scenario block at double newline or next heading
                if trimmed.is_empty() && lines.len() > 1 {
                    // Check if previous lines had content
                    let prev_empty = lines
                        .get(lines.len() - 2)
                        .map(|l| l.trim().is_empty())
                        .unwrap_or(false);
                    if prev_empty {
                        break;
                    }
                }
            }
        }

        lines.join("\n").trim().to_string()
    }

    /// Parse inline requirements (when they're in list format).
    fn parse_inline_requirements(content: &str) -> Vec<Requirement> {
        let mut requirements = Vec::new();

        // Look for list items that look like requirements
        let req_pattern = Regex::new(r"(?m)^[-*]\s+(.+(?:SHALL|MUST|SHOULD).+)$").unwrap();

        for cap in req_pattern.captures_iter(content) {
            if let Some(req_text) = cap.get(1) {
                let text = req_text.as_str().trim().to_string();
                // These inline requirements typically don't have separate scenarios
                // The scenario is often inline or follows
                requirements.push(Requirement::with_text(text));
            }
        }

        requirements
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_REQUIREMENT: &str = r#"
### The system SHALL provide authentication

#### Scenario: Successful login
- **WHEN** user provides valid credentials
- **THEN** system grants access

#### Scenario: Failed login
- **WHEN** user provides invalid credentials
- **THEN** system denies access
"#;

    #[test]
    fn test_parse_requirements() {
        let requirements = RequirementBlockParser::parse(SAMPLE_REQUIREMENT);

        assert_eq!(requirements.len(), 1);
        assert!(requirements[0].text.contains("authentication"));
        assert_eq!(requirements[0].scenarios.len(), 2);
    }

    #[test]
    fn test_inline_requirements() {
        let content = r#"
## Requirements

- The system SHALL do X
- The system MUST do Y
- Something else
"#;

        let requirements = RequirementBlockParser::parse(content);
        assert_eq!(requirements.len(), 2);
    }
}
