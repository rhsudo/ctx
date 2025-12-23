//! Delta operations for tracking changes between spec versions.

use serde::{Deserialize, Serialize};

use super::Requirement;

/// The type of delta operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum DeltaOperation {
    /// A new requirement is being added
    Added,
    /// An existing requirement is being modified
    Modified,
    /// An existing requirement is being removed
    Removed,
    /// An existing requirement is being renamed
    Renamed,
}

impl DeltaOperation {
    /// Get the section header text for this operation type.
    pub fn section_header(&self) -> &'static str {
        match self {
            DeltaOperation::Added => "ADDED Requirements",
            DeltaOperation::Modified => "MODIFIED Requirements",
            DeltaOperation::Removed => "REMOVED Requirements",
            DeltaOperation::Renamed => "RENAMED Requirements",
        }
    }

    /// Parse a section header to determine the operation type.
    pub fn from_section_header(header: &str) -> Option<Self> {
        let normalized = header.to_uppercase();
        if normalized.contains("ADDED") {
            Some(DeltaOperation::Added)
        } else if normalized.contains("MODIFIED") {
            Some(DeltaOperation::Modified)
        } else if normalized.contains("REMOVED") {
            Some(DeltaOperation::Removed)
        } else if normalized.contains("RENAMED") {
            Some(DeltaOperation::Renamed)
        } else {
            None
        }
    }
}

impl std::fmt::Display for DeltaOperation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DeltaOperation::Added => write!(f, "ADDED"),
            DeltaOperation::Modified => write!(f, "MODIFIED"),
            DeltaOperation::Removed => write!(f, "REMOVED"),
            DeltaOperation::Renamed => write!(f, "RENAMED"),
        }
    }
}

/// A delta representing a change to a spec.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delta {
    /// The spec this delta applies to
    pub spec: String,

    /// The type of operation
    pub operation: DeltaOperation,

    /// Human-readable description of the change
    pub description: String,

    /// The requirement(s) being added/modified (not used for REMOVED)
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub requirements: Vec<Requirement>,

    /// For RENAMED operations: the original requirement text/header
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,

    /// For RENAMED operations: the new requirement text/header
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,

    /// For REMOVED operations: the requirement reference being removed
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed_ref: Option<String>,
}

impl Delta {
    /// Create a new ADDED delta.
    pub fn added(spec: impl Into<String>, requirements: Vec<Requirement>) -> Self {
        let spec = spec.into();
        let desc = if requirements.len() == 1 {
            format!("Add requirement: {}", requirements[0].text)
        } else {
            format!("Add {} requirements", requirements.len())
        };

        Self {
            spec,
            operation: DeltaOperation::Added,
            description: desc,
            requirements,
            from: None,
            to: None,
            removed_ref: None,
        }
    }

    /// Create a new MODIFIED delta.
    pub fn modified(spec: impl Into<String>, requirements: Vec<Requirement>) -> Self {
        let spec = spec.into();
        let desc = if requirements.len() == 1 {
            format!("Modify requirement: {}", requirements[0].text)
        } else {
            format!("Modify {} requirements", requirements.len())
        };

        Self {
            spec,
            operation: DeltaOperation::Modified,
            description: desc,
            requirements,
            from: None,
            to: None,
            removed_ref: None,
        }
    }

    /// Create a new REMOVED delta.
    pub fn removed(spec: impl Into<String>, removed_ref: impl Into<String>) -> Self {
        let removed_ref = removed_ref.into();
        Self {
            spec: spec.into(),
            operation: DeltaOperation::Removed,
            description: format!("Remove requirement: {}", removed_ref),
            requirements: Vec::new(),
            from: None,
            to: None,
            removed_ref: Some(removed_ref),
        }
    }

    /// Create a new RENAMED delta.
    pub fn renamed(spec: impl Into<String>, from: impl Into<String>, to: impl Into<String>) -> Self {
        let from_str = from.into();
        let to_str = to.into();
        Self {
            spec: spec.into(),
            operation: DeltaOperation::Renamed,
            description: format!("Rename requirement from '{}' to '{}'", from_str, to_str),
            requirements: Vec::new(),
            from: Some(from_str),
            to: Some(to_str),
            removed_ref: None,
        }
    }

    /// Set a custom description.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::schema::Scenario;

    #[test]
    fn test_delta_operation_from_header() {
        assert_eq!(
            DeltaOperation::from_section_header("## ADDED Requirements"),
            Some(DeltaOperation::Added)
        );
        assert_eq!(
            DeltaOperation::from_section_header("## MODIFIED Requirements"),
            Some(DeltaOperation::Modified)
        );
        assert_eq!(
            DeltaOperation::from_section_header("## REMOVED Requirements"),
            Some(DeltaOperation::Removed)
        );
        assert_eq!(
            DeltaOperation::from_section_header("## Something Else"),
            None
        );
    }

    #[test]
    fn test_added_delta() {
        let req = Requirement::new(
            "The system SHALL do X",
            vec![Scenario::new("- **WHEN** A\n- **THEN** B")],
        );
        let delta = Delta::added("cli", vec![req]);

        assert_eq!(delta.operation, DeltaOperation::Added);
        assert_eq!(delta.spec, "cli");
        assert!(delta.description.contains("Add requirement"));
    }
}
