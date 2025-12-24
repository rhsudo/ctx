//! Validation pipeline for agent-generated changes
//!
//! Runs configurable validation commands (e.g., cargo check, cargo fmt)
//! before accepting changes.

use anyhow::{Context, Result};
use std::path::Path;
use std::process::Command;

use crate::config::AgentConfig;

/// Result of running validation
#[derive(Debug, Clone)]
pub struct ValidationResult {
    /// Whether all validations passed
    pub success: bool,
    /// Output from the check command
    pub check_output: Option<CommandOutput>,
    /// Output from the format check command
    pub format_output: Option<CommandOutput>,
}

/// Output from a command
#[derive(Debug, Clone)]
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
    use crate::config::ValidatorConfig;
    use std::fs;
    use tempfile::TempDir;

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

    #[tokio::test]
    async fn test_validator_with_real_cargo_check_valid_file() {
        // Create a temp directory with a valid Rust file
        let temp_dir = TempDir::new().unwrap();
        let cargo_toml = temp_dir.path().join("Cargo.toml");
        let src_dir = temp_dir.path().join("src");
        fs::create_dir(&src_dir).unwrap();
        let main_rs = src_dir.join("main.rs");

        // Write minimal Cargo.toml
        fs::write(
            &cargo_toml,
            r#"[package]
name = "test-pkg"
version = "0.1.0"
edition = "2021"
"#,
        )
        .unwrap();

        // Write valid Rust code
        fs::write(
            &main_rs,
            r#"fn main() {
    println!("Hello, world!");
}
"#,
        )
        .unwrap();

        // Configure validator with root_dir
        let mut validators = std::collections::HashMap::new();
        validators.insert(
            "rust".to_string(),
            ValidatorConfig {
                check: Some("cargo check".to_string()),
                format_check: None, // Skip format check for simpler test
            },
        );

        let config = AgentConfig {
            validators,
            root_dir: Some(temp_dir.path().to_path_buf()),
            ..Default::default()
        };

        let validator = Validator::new(config);
        let result = validator.validate(&main_rs).await.unwrap();

        assert!(result.success, "cargo check should pass for valid Rust code");
        assert!(result.check_output.is_some());
        assert!(result.check_output.as_ref().unwrap().success);
    }

    #[tokio::test]
    async fn test_validator_with_real_cargo_check_invalid_file() {
        // Create a temp directory with an invalid Rust file
        let temp_dir = TempDir::new().unwrap();
        let cargo_toml = temp_dir.path().join("Cargo.toml");
        let src_dir = temp_dir.path().join("src");
        fs::create_dir(&src_dir).unwrap();
        let main_rs = src_dir.join("main.rs");

        // Write minimal Cargo.toml
        fs::write(
            &cargo_toml,
            r#"[package]
name = "test-pkg"
version = "0.1.0"
edition = "2021"
"#,
        )
        .unwrap();

        // Write invalid Rust code (missing semicolon)
        fs::write(
            &main_rs,
            r#"fn main() {
    let x = 42
    println!("x = {}", x);
}
"#,
        )
        .unwrap();

        // Configure validator with root_dir
        let mut validators = std::collections::HashMap::new();
        validators.insert(
            "rust".to_string(),
            ValidatorConfig {
                check: Some("cargo check".to_string()),
                format_check: None,
            },
        );

        let config = AgentConfig {
            validators,
            root_dir: Some(temp_dir.path().to_path_buf()),
            ..Default::default()
        };

        let validator = Validator::new(config);
        let result = validator.validate(&main_rs).await.unwrap();

        assert!(!result.success, "cargo check should fail for invalid Rust code");
        assert!(result.check_output.is_some());
        assert!(!result.check_output.as_ref().unwrap().success);
        // The error should mention the missing semicolon
        let stderr = &result.check_output.as_ref().unwrap().stderr;
        assert!(
            stderr.contains("expected") || stderr.contains("error"),
            "stderr should contain error message: {}",
            stderr
        );
    }
}
