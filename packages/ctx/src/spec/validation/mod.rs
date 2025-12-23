//! Validation engine for specs and changes.

mod report;
mod rules;
mod validator;

pub use report::{ValidationIssue, ValidationLevel, ValidationReport};
pub use rules::ValidationRule;
pub use validator::{Validator, ValidatorConfig};
