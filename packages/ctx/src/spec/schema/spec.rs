//! Spec data model representing a specification document.

use serde::{Deserialize, Serialize};

use super::Requirement;

/// A specification document with purpose and requirements.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spec {
    /// The spec name (derived from directory name)
    pub name: String,

    /// The purpose/overview of this spec
    pub purpose: String,

    /// All requirements in this spec
    pub requirements: Vec<Requirement>,
}

impl Spec {
    /// Create a new spec.
    pub fn new(name: impl Into<String>, purpose: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            purpose: purpose.into(),
            requirements: Vec::new(),
        }
    }

    /// Add a requirement to this spec.
    pub fn add_requirement(&mut self, requirement: Requirement) {
        self.requirements.push(requirement);
    }

    /// Get the count of requirements.
    pub fn requirement_count(&self) -> usize {
        self.requirements.len()
    }

    /// Find a requirement by its text (case-insensitive partial match).
    pub fn find_requirement(&self, text: &str) -> Option<&Requirement> {
        let search = text.to_lowercase();
        self.requirements
            .iter()
            .find(|r| r.text.to_lowercase().contains(&search))
    }

    /// Find a requirement index by its text.
    pub fn find_requirement_index(&self, text: &str) -> Option<usize> {
        let search = text.to_lowercase();
        self.requirements
            .iter()
            .position(|r| r.text.to_lowercase().contains(&search))
    }

    /// Remove a requirement by its text.
    pub fn remove_requirement(&mut self, text: &str) -> Option<Requirement> {
        if let Some(idx) = self.find_requirement_index(text) {
            Some(self.requirements.remove(idx))
        } else {
            None
        }
    }

    /// Update a requirement by its text.
    pub fn update_requirement(&mut self, old_text: &str, new_requirement: Requirement) -> bool {
        if let Some(idx) = self.find_requirement_index(old_text) {
            self.requirements[idx] = new_requirement;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::schema::Scenario;

    #[test]
    fn test_spec_creation() {
        let spec = Spec::new("auth", "Authentication and authorization features");
        assert_eq!(spec.name, "auth");
        assert!(spec.purpose.contains("Authentication"));
        assert_eq!(spec.requirement_count(), 0);
    }

    #[test]
    fn test_find_requirement() {
        let mut spec = Spec::new("test", "Test spec");
        spec.add_requirement(Requirement::new(
            "The system SHALL authenticate users",
            vec![Scenario::new("- **WHEN** login\n- **THEN** success")],
        ));

        assert!(spec.find_requirement("authenticate").is_some());
        assert!(spec.find_requirement("AUTHENTICATE").is_some()); // case insensitive
        assert!(spec.find_requirement("nonexistent").is_none());
    }
}
