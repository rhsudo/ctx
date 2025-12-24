//! Validation pipeline for agent-generated changes
//!
//! Runs configurable validation commands (e.g., cargo check, cargo fmt)
//! before accepting changes.

use anyhow::{Context, Result};
use std::path::Path;
use std::process::Command;

use crate::config::AgentConfig;

/// Result of running validation
#[derive(Debug)]
pub struct ValidationResult {
    /// Whether all validations passed
    pub success: bool,
    /// Output from the check command
    pub check_output: Option<CommandOutput>,
    /// Output from the format check command
    pub format_output: Option<CommandOutput>,
}

/// Output from a command
#[derive(Debug)]
pub struct CommandOutput {
    pub command: String,
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Validates agent-generated changes
pub struct Validator {
    config: AgentConfig,
}

impl Validator {
    /// Create a new validator
    pub fn new(config: AgentConfig) -> Self {
        Self { config }
    }

    /// Validate a file after changes have been applied
    pub async fn validate(&self, file_path: &Path) -> Result<ValidationResult> {
        let extension = file_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");

        let validator_config = self.config.get_validator(extension);

        if validator_config.is_none() {
            // No validator configured for this file type
            return Ok(ValidationResult {
                success: true,
                check_output: None,
                format_output: None,
            });
        }

        let validator_config = validator_config.unwrap();
        let work_dir = self.config.root_dir.clone().unwrap_or_else(|| {
            file_path
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
        });

        let mut result = ValidationResult {
            success: true,
            check_output: None,
            format_output: None,
        };

        // Run check command
        if let Some(ref check_cmd) = validator_config.check {
            let output = self.run_command(check_cmd, &work_dir).await?;
            result.success = result.success && output.success;
            result.check_output = Some(output);
        }

        // Run format check command (only if check passed)
        if result.success {
            if let Some(ref format_cmd) = validator_config.format_check {
                let output = self.run_command(format_cmd, &work_dir).await?;
                result.success = result.success && output.success;
                result.format_output = Some(output);
            }
        }

        Ok(result)
    }

    /// Run a shell command and capture output
    async fn run_command(&self, command: &str, work_dir: &Path) -> Result<CommandOutput> {
        tracing::debug!("Running validation command: {}", command);

        let output = Command::new("sh")
            .args(["-c", command])
            .current_dir(work_dir)
            .output()
            .with_context(|| format!("Failed to run command: {}", command))?;

        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();

        Ok(CommandOutput {
            command: command.to_string(),
            success: output.status.success(),
            stdout,
            stderr,
        })
    }
}

impl ValidationResult {
    /// Get a human-readable summary of the validation result
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();

        if let Some(ref check) = self.check_output {
            if check.success {
                parts.push(format!("✓ {} passed", check.command));
            } else {
                parts.push(format!("✗ {} failed:\n{}", check.command, check.stderr));
            }
        }

        if let Some(ref format) = self.format_output {
            if format.success {
                parts.push(format!("✓ {} passed", format.command));
            } else {
                parts.push(format!("✗ {} failed:\n{}", format.command, format.stderr));
            }
        }

        if parts.is_empty() {
            "No validation configured".to_string()
        } else {
            parts.join("\n")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_validator_no_config() {
        let config = AgentConfig {
            validators: std::collections::HashMap::new(),
            ..Default::default()
        };
        let validator = Validator::new(config);

        // Should pass when no validator is configured
        let result = validator
            .validate(Path::new("test.unknown"))
            .await
            .unwrap();
        assert!(result.success);
    }
}
