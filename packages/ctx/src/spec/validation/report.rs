//! Validation report types.

use serde::{Deserialize, Serialize};

/// Severity level of a validation issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ValidationLevel {
    /// Critical error that must be fixed
    Error,
    /// Warning that should be addressed
    Warning,
    /// Informational note
    Info,
}

impl std::fmt::Display for ValidationLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ValidationLevel::Error => write!(f, "ERROR"),
            ValidationLevel::Warning => write!(f, "WARNING"),
            ValidationLevel::Info => write!(f, "INFO"),
        }
    }
}

/// A single validation issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationIssue {
    /// Severity level
    pub level: ValidationLevel,
    /// Path to the problematic element (e.g., "requirements[0].scenarios")
    pub path: String,
    /// Human-readable message
    pub message: String,
    /// Optional suggestion for fixing
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}

impl ValidationIssue {
    /// Create a new error issue.
    pub fn error(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            level: ValidationLevel::Error,
            path: path.into(),
            message: message.into(),
            suggestion: None,
        }
    }

    /// Create a new warning issue.
    pub fn warning(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            level: ValidationLevel::Warning,
            path: path.into(),
            message: message.into(),
            suggestion: None,
        }
    }

    /// Create a new info issue.
    pub fn info(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            level: ValidationLevel::Info,
            path: path.into(),
            message: message.into(),
            suggestion: None,
        }
    }

    /// Add a suggestion to this issue.
    pub fn with_suggestion(mut self, suggestion: impl Into<String>) -> Self {
        self.suggestion = Some(suggestion.into());
        self
    }

    /// Check if this is an error.
    pub fn is_error(&self) -> bool {
        matches!(self.level, ValidationLevel::Error)
    }

    /// Check if this is a warning.
    pub fn is_warning(&self) -> bool {
        matches!(self.level, ValidationLevel::Warning)
    }
}

/// A complete validation report for an item.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationReport {
    /// Name of the validated item
    pub name: String,
    /// Whether validation passed (no errors)
    pub valid: bool,
    /// Count of errors
    pub error_count: usize,
    /// Count of warnings
    pub warning_count: usize,
    /// All issues found
    pub issues: Vec<ValidationIssue>,
}

impl ValidationReport {
    /// Create a new empty report.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            valid: true,
            error_count: 0,
            warning_count: 0,
            issues: Vec::new(),
        }
    }

    /// Add an issue to the report.
    pub fn add_issue(&mut self, issue: ValidationIssue) {
        match issue.level {
            ValidationLevel::Error => {
                self.error_count += 1;
                self.valid = false;
            }
            ValidationLevel::Warning => {
                self.warning_count += 1;
            }
            ValidationLevel::Info => {}
        }
        self.issues.push(issue);
    }

    /// Add multiple issues.
    pub fn add_issues(&mut self, issues: impl IntoIterator<Item = ValidationIssue>) {
        for issue in issues {
            self.add_issue(issue);
        }
    }

    /// Merge another report into this one.
    pub fn merge(&mut self, other: ValidationReport) {
        self.add_issues(other.issues);
    }

    /// Get all errors.
    pub fn errors(&self) -> impl Iterator<Item = &ValidationIssue> {
        self.issues.iter().filter(|i| i.is_error())
    }

    /// Get all warnings.
    pub fn warnings(&self) -> impl Iterator<Item = &ValidationIssue> {
        self.issues.iter().filter(|i| i.is_warning())
    }

    /// Check if there are any issues.
    pub fn has_issues(&self) -> bool {
        !self.issues.is_empty()
    }

    /// Get a summary string.
    pub fn summary(&self) -> String {
        if self.valid && !self.has_issues() {
            format!("{}: PASS", self.name)
        } else if self.valid {
            format!(
                "{}: PASS ({} warning{})",
                self.name,
                self.warning_count,
                if self.warning_count == 1 { "" } else { "s" }
            )
        } else {
            format!(
                "{}: FAIL ({} error{}, {} warning{})",
                self.name,
                self.error_count,
                if self.error_count == 1 { "" } else { "s" },
                self.warning_count,
                if self.warning_count == 1 { "" } else { "s" }
            )
        }
    }
}

impl Default for ValidationReport {
    fn default() -> Self {
        Self::new("unknown")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_report_with_errors() {
        let mut report = ValidationReport::new("test-change");
        report.add_issue(ValidationIssue::error("why", "Missing Why section"));
        report.add_issue(ValidationIssue::warning("purpose", "Purpose too short"));

        assert!(!report.valid);
        assert_eq!(report.error_count, 1);
        assert_eq!(report.warning_count, 1);
    }

    #[test]
    fn test_report_summary() {
        let mut report = ValidationReport::new("test");
        assert!(report.summary().contains("PASS"));

        report.add_issue(ValidationIssue::error("x", "Error"));
        assert!(report.summary().contains("FAIL"));
    }
}
