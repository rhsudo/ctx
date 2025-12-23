//! Requirement and Scenario data models.

use serde::{Deserialize, Serialize};

/// A scenario describing a specific behavior of a requirement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scenario {
    /// The scenario title/name (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,

    /// Raw text content of the scenario (WHEN/THEN format)
    pub raw_text: String,
}

impl Scenario {
    /// Create a new scenario from raw text.
    pub fn new(raw_text: impl Into<String>) -> Self {
        Self {
            title: None,
            raw_text: raw_text.into(),
        }
    }

    /// Create a scenario with a title.
    pub fn with_title(title: impl Into<String>, raw_text: impl Into<String>) -> Self {
        Self {
            title: Some(title.into()),
            raw_text: raw_text.into(),
        }
    }
}

/// A requirement with its scenarios.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requirement {
    /// The requirement text (usually starts with "The system SHALL...")
    pub text: String,

    /// Scenarios that specify the requirement behavior
    pub scenarios: Vec<Scenario>,
}

impl Requirement {
    /// Create a new requirement with text and scenarios.
    pub fn new(text: impl Into<String>, scenarios: Vec<Scenario>) -> Self {
        Self {
            text: text.into(),
            scenarios,
        }
    }

    /// Create a requirement with just text (no scenarios yet).
    pub fn with_text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            scenarios: Vec::new(),
        }
    }

    /// Add a scenario to this requirement.
    pub fn add_scenario(&mut self, scenario: Scenario) {
        self.scenarios.push(scenario);
    }

    /// Check if this requirement has any scenarios.
    pub fn has_scenarios(&self) -> bool {
        !self.scenarios.is_empty()
    }

    /// Check if the requirement uses normative language (SHALL/MUST).
    pub fn uses_normative_language(&self) -> bool {
        let text_upper = self.text.to_uppercase();
        text_upper.contains("SHALL") || text_upper.contains("MUST")
    }

    /// Check if the requirement uses weaker language (SHOULD/MAY).
    pub fn uses_weak_language(&self) -> bool {
        let text_upper = self.text.to_uppercase();
        text_upper.contains("SHOULD") || text_upper.contains("MAY")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_requirement_creation() {
        let req = Requirement::with_text("The system SHALL support X");
        assert_eq!(req.text, "The system SHALL support X");
        assert!(req.scenarios.is_empty());
    }

    #[test]
    fn test_scenario_creation() {
        let scenario = Scenario::new("- **WHEN** X\n- **THEN** Y");
        assert!(scenario.title.is_none());
        assert!(scenario.raw_text.contains("WHEN"));
    }

    #[test]
    fn test_normative_language() {
        let shall = Requirement::with_text("The system SHALL do X");
        let must = Requirement::with_text("The system MUST do Y");
        let should = Requirement::with_text("The system SHOULD do Z");

        assert!(shall.uses_normative_language());
        assert!(must.uses_normative_language());
        assert!(!should.uses_normative_language());
        assert!(should.uses_weak_language());
    }
}
