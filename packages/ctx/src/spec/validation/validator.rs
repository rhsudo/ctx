//! Main validation engine.

use super::rules::ValidationRules;
use super::{ValidationIssue, ValidationReport};
use crate::spec::schema::{Change, Spec};

/// Configuration for the validator.
#[derive(Debug, Clone)]
pub struct ValidatorConfig {
    /// Enable strict mode with additional rules
    pub strict: bool,
    /// Minimum purpose length (strict mode only)
    pub min_purpose_length: usize,
    /// Maximum requirement text length (strict mode only)
    pub max_requirement_length: usize,
}

impl Default for ValidatorConfig {
    fn default() -> Self {
        Self {
            strict: false,
            min_purpose_length: 10,
            max_requirement_length: 500,
        }
    }
}

impl ValidatorConfig {
    /// Create a strict configuration.
    pub fn strict() -> Self {
        Self {
            strict: true,
            ..Default::default()
        }
    }
}

/// Validator for specs and changes.
pub struct Validator {
    config: ValidatorConfig,
}

impl Validator {
    /// Create a new validator with default configuration.
    pub fn new() -> Self {
        Self {
            config: ValidatorConfig::default(),
        }
    }

    /// Create a validator with the given configuration.
    pub fn with_config(config: ValidatorConfig) -> Self {
        Self { config }
    }

    /// Create a validator in strict mode.
    pub fn strict() -> Self {
        Self {
            config: ValidatorConfig::strict(),
        }
    }

    /// Check if strict mode is enabled.
    pub fn is_strict(&self) -> bool {
        self.config.strict
    }

    /// Validate a spec.
    pub fn validate_spec(&self, spec: &Spec) -> ValidationReport {
        let mut report = ValidationReport::new(&spec.name);

        // Basic rules
        if let Some(issue) = ValidationRules::spec_has_purpose(spec) {
            report.add_issue(issue);
        }

        if let Some(issue) = ValidationRules::spec_has_requirements(spec) {
            report.add_issue(issue);
        }

        // Strict mode rules
        if self.config.strict {
            if let Some(issue) =
                ValidationRules::spec_purpose_min_length(spec, self.config.min_purpose_length)
            {
                report.add_issue(issue);
            }
        }

        // Validate each requirement
        for (i, req) in spec.requirements.iter().enumerate() {
            if let Some(issue) = ValidationRules::requirement_has_scenarios(req, i) {
                report.add_issue(issue);
            }

            // Strict mode requirement rules
            if self.config.strict {
                if let Some(issue) = ValidationRules::requirement_uses_normative_language(req, i) {
                    report.add_issue(issue);
                }

                if let Some(issue) =
                    ValidationRules::requirement_max_length(req, i, self.config.max_requirement_length)
                {
                    report.add_issue(issue);
                }
            }

            // Validate each scenario
            for (j, scenario) in req.scenarios.iter().enumerate() {
                if let Some(issue) =
                    ValidationRules::scenario_has_when_then(&scenario.raw_text, i, j)
                {
                    report.add_issue(issue);
                }
            }
        }

        report
    }

    /// Validate a change.
    pub fn validate_change(&self, change: &Change) -> ValidationReport {
        let mut report = ValidationReport::new(&change.id);

        // Basic rules
        if let Some(issue) = ValidationRules::change_has_why(change) {
            report.add_issue(issue);
        }

        if let Some(issue) = ValidationRules::change_has_deltas(change) {
            report.add_issue(issue);
        }

        if let Some(issue) = ValidationRules::change_has_what_changes(change) {
            report.add_issue(issue);
        }

        if let Some(issue) = ValidationRules::change_has_tasks(change) {
            report.add_issue(issue);
        }

        // Validate requirements in deltas
        for delta in &change.deltas {
            for (i, req) in delta.requirements.iter().enumerate() {
                let path_prefix = format!("deltas[{}].requirements[{}]", delta.spec, i);

                if req.scenarios.is_empty() {
                    report.add_issue(ValidationIssue::error(
                        format!("{}.scenarios", path_prefix),
                        format!(
                            "Requirement in delta for '{}' must have at least one scenario",
                            delta.spec
                        ),
                    ));
                }

                // Strict mode checks
                if self.config.strict {
                    if !req.uses_normative_language() {
                        report.add_issue(ValidationIssue::warning(
                            format!("{}.text", path_prefix),
                            "Requirement does not use normative language (SHALL/MUST)",
                        ));
                    }

                    if req.text.len() > self.config.max_requirement_length {
                        report.add_issue(ValidationIssue::warning(
                            format!("{}.text", path_prefix),
                            format!(
                                "Requirement text exceeds {} characters",
                                self.config.max_requirement_length
                            ),
                        ));
                    }
                }

                // Validate scenarios in delta requirements
                for (j, scenario) in req.scenarios.iter().enumerate() {
                    if let Some(mut issue) =
                        ValidationRules::scenario_has_when_then(&scenario.raw_text, i, j)
                    {
                        // Update the path to include delta context
                        issue.path = format!("{}.scenarios[{}]", path_prefix, j);
                        report.add_issue(issue);
                    }
                }
            }
        }

        report
    }
}

impl Default for Validator {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::schema::{Delta, Requirement, Scenario};

    fn sample_valid_spec() -> Spec {
        let mut spec = Spec::new("auth", "This spec defines authentication requirements");
        spec.add_requirement(Requirement::new(
            "The system SHALL authenticate users",
            vec![Scenario::new("- **WHEN** user logs in\n- **THEN** validate credentials")],
        ));
        spec
    }

    fn sample_invalid_spec() -> Spec {
        let mut spec = Spec::new("bad", "");
        spec.add_requirement(Requirement::with_text("Do something"));
        spec
    }

    #[test]
    fn test_validate_valid_spec() {
        let validator = Validator::new();
        let report = validator.validate_spec(&sample_valid_spec());

        assert!(report.valid);
        assert_eq!(report.error_count, 0);
    }

    #[test]
    fn test_validate_invalid_spec() {
        let validator = Validator::new();
        let report = validator.validate_spec(&sample_invalid_spec());

        assert!(!report.valid);
        assert!(report.error_count > 0);
    }

    #[test]
    fn test_strict_mode() {
        let validator = Validator::strict();
        let mut spec = sample_valid_spec();

        // Add a requirement without normative language
        spec.add_requirement(Requirement::new(
            "Users can reset passwords",
            vec![Scenario::new("- **WHEN** reset\n- **THEN** email sent")],
        ));

        let report = validator.validate_spec(&spec);
        assert!(report.warning_count > 0);
    }

    #[test]
    fn test_validate_change() {
        let validator = Validator::new();

        let mut change = Change::new("add-feature")
            .with_why("Users need this feature")
            .with_what_changes("Add new command");

        change.add_delta(Delta::added(
            "cli",
            vec![Requirement::new(
                "The system SHALL support X",
                vec![Scenario::new("- **WHEN** X\n- **THEN** Y")],
            )],
        ));

        let report = validator.validate_change(&change);
        // Should pass basic validation (tasks warning is expected)
        assert!(report.valid);
    }
}
