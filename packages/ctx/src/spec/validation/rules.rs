//! Validation rules for specs and changes.

use super::ValidationIssue;
use crate::spec::schema::{Change, Requirement, Spec};

/// A validation rule that can be applied to specs or changes.
pub trait ValidationRule {
    /// Get the rule name.
    fn name(&self) -> &'static str;

    /// Check if this rule applies in strict mode only.
    fn strict_only(&self) -> bool {
        false
    }
}

/// Collection of validation rules.
pub struct ValidationRules;

impl ValidationRules {
    // ==================== Spec Rules ====================

    /// Validate that a spec has a non-empty purpose.
    pub fn spec_has_purpose(spec: &Spec) -> Option<ValidationIssue> {
        if spec.purpose.trim().is_empty() {
            Some(ValidationIssue::error(
                "purpose",
                "Spec must have a Purpose section",
            ))
        } else {
            None
        }
    }

    /// Validate that purpose is at least 10 characters (strict mode).
    pub fn spec_purpose_min_length(spec: &Spec, min_length: usize) -> Option<ValidationIssue> {
        if spec.purpose.trim().len() < min_length {
            Some(
                ValidationIssue::error(
                    "purpose",
                    format!(
                        "Purpose must be at least {} characters (got {})",
                        min_length,
                        spec.purpose.trim().len()
                    ),
                )
                .with_suggestion("Add more detail to the Purpose section"),
            )
        } else {
            None
        }
    }

    /// Validate that a spec has at least one requirement.
    pub fn spec_has_requirements(spec: &Spec) -> Option<ValidationIssue> {
        if spec.requirements.is_empty() {
            Some(
                ValidationIssue::warning(
                    "requirements",
                    "Spec has no requirements defined",
                )
                .with_suggestion("Add requirements using ### headings"),
            )
        } else {
            None
        }
    }

    /// Validate that all requirements have scenarios.
    pub fn requirement_has_scenarios(
        req: &Requirement,
        index: usize,
    ) -> Option<ValidationIssue> {
        if req.scenarios.is_empty() {
            Some(ValidationIssue::error(
                format!("requirements[{}].scenarios", index),
                format!("Requirement '{}' must have at least one scenario",
                    truncate_text(&req.text, 50)),
            ))
        } else {
            None
        }
    }

    /// Validate that requirement uses normative language (strict mode).
    pub fn requirement_uses_normative_language(
        req: &Requirement,
        index: usize,
    ) -> Option<ValidationIssue> {
        if !req.uses_normative_language() {
            if req.uses_weak_language() {
                Some(
                    ValidationIssue::warning(
                        format!("requirements[{}].text", index),
                        "Requirement uses SHOULD instead of SHALL/MUST",
                    )
                    .with_suggestion("Consider using SHALL or MUST for mandatory requirements"),
                )
            } else {
                Some(
                    ValidationIssue::warning(
                        format!("requirements[{}].text", index),
                        "Requirement does not use normative language (SHALL/MUST)",
                    )
                    .with_suggestion("Requirements should start with 'The system SHALL...'"),
                )
            }
        } else {
            None
        }
    }

    /// Validate that requirement text is not too long (strict mode).
    pub fn requirement_max_length(
        req: &Requirement,
        index: usize,
        max_length: usize,
    ) -> Option<ValidationIssue> {
        if req.text.len() > max_length {
            Some(
                ValidationIssue::warning(
                    format!("requirements[{}].text", index),
                    format!(
                        "Requirement text exceeds {} characters (got {})",
                        max_length,
                        req.text.len()
                    ),
                )
                .with_suggestion("Consider breaking into multiple requirements"),
            )
        } else {
            None
        }
    }

    // ==================== Change Rules ====================

    /// Validate that a change has a Why section.
    pub fn change_has_why(change: &Change) -> Option<ValidationIssue> {
        if change.why.trim().is_empty() {
            Some(ValidationIssue::error(
                "why",
                "Change must have a Why section explaining the motivation",
            ))
        } else {
            None
        }
    }

    /// Validate that a change has at least one delta.
    pub fn change_has_deltas(change: &Change) -> Option<ValidationIssue> {
        if change.deltas.is_empty() {
            Some(ValidationIssue::error(
                "deltas",
                "Change must have at least one delta (spec modification)",
            ))
        } else {
            None
        }
    }

    /// Validate that a change has a What Changes section.
    pub fn change_has_what_changes(change: &Change) -> Option<ValidationIssue> {
        if change.what_changes.trim().is_empty() {
            Some(
                ValidationIssue::warning(
                    "what_changes",
                    "Change should have a What Changes section",
                )
                .with_suggestion("Add a section describing what will be modified"),
            )
        } else {
            None
        }
    }

    /// Validate that a change has tasks defined.
    pub fn change_has_tasks(change: &Change) -> Option<ValidationIssue> {
        if change.tasks.is_empty() {
            Some(
                ValidationIssue::warning(
                    "tasks",
                    "Change has no tasks defined in tasks.md",
                )
                .with_suggestion("Add a task list for implementation tracking"),
            )
        } else {
            None
        }
    }

    // ==================== Scenario Rules ====================

    /// Validate scenario format (should have WHEN/THEN).
    pub fn scenario_has_when_then(
        raw_text: &str,
        req_index: usize,
        scenario_index: usize,
    ) -> Option<ValidationIssue> {
        let upper = raw_text.to_uppercase();
        if !upper.contains("WHEN") && !upper.contains("GIVEN") {
            Some(
                ValidationIssue::warning(
                    format!("requirements[{}].scenarios[{}]", req_index, scenario_index),
                    "Scenario should include WHEN or GIVEN clause",
                )
                .with_suggestion("Format: - **WHEN** condition\n- **THEN** result"),
            )
        } else if !upper.contains("THEN") {
            Some(
                ValidationIssue::warning(
                    format!("requirements[{}].scenarios[{}]", req_index, scenario_index),
                    "Scenario should include THEN clause",
                )
                .with_suggestion("Add - **THEN** expected behavior"),
            )
        } else {
            None
        }
    }
}

/// Truncate text with ellipsis for display.
fn truncate_text(text: &str, max_len: usize) -> String {
    if text.len() <= max_len {
        text.to_string()
    } else {
        format!("{}...", &text[..max_len - 3])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::schema::Scenario;

    #[test]
    fn test_spec_has_purpose() {
        let empty_spec = Spec::new("test", "");
        let good_spec = Spec::new("test", "This spec describes authentication");

        assert!(ValidationRules::spec_has_purpose(&empty_spec).is_some());
        assert!(ValidationRules::spec_has_purpose(&good_spec).is_none());
    }

    #[test]
    fn test_requirement_has_scenarios() {
        let no_scenarios = Requirement::with_text("The system SHALL do X");
        let with_scenarios = Requirement::new(
            "The system SHALL do X",
            vec![Scenario::new("- **WHEN** A\n- **THEN** B")],
        );

        assert!(ValidationRules::requirement_has_scenarios(&no_scenarios, 0).is_some());
        assert!(ValidationRules::requirement_has_scenarios(&with_scenarios, 0).is_none());
    }

    #[test]
    fn test_change_has_why() {
        let no_why = Change::new("test");
        let with_why = Change::new("test").with_why("We need this because...");

        assert!(ValidationRules::change_has_why(&no_why).is_some());
        assert!(ValidationRules::change_has_why(&with_why).is_none());
    }
}
