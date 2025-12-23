//! Validate command implementation.

use anyhow::Result;
use colored::Colorize;
use serde_json::json;
use std::path::Path;

use crate::spec::parsers::{ChangeParser, MarkdownParser, RequirementBlockParser};
use crate::spec::schema::Spec;
use crate::spec::utils::{discover_changes, discover_specs, find_item, find_openspec_root, ItemType};
use crate::spec::validation::{ValidationLevel, ValidationReport, Validator, ValidatorConfig};

/// Validate changes or specs.
pub async fn validate(
    path: &Path,
    name: Option<&str>,
    all: bool,
    changes_only: bool,
    specs_only: bool,
    strict: bool,
    json_output: bool,
) -> Result<()> {
    let openspec_root =
        find_openspec_root(path).ok_or_else(|| anyhow::anyhow!("No openspec directory found"))?;

    let config = if strict {
        ValidatorConfig::strict()
    } else {
        ValidatorConfig::default()
    };
    let validator = Validator::with_config(config);

    if all {
        validate_all(&openspec_root, &validator, changes_only, specs_only, json_output).await
    } else if let Some(item_name) = name {
        validate_single(&openspec_root, item_name, &validator, json_output).await
    } else {
        // Default to validating all
        validate_all(&openspec_root, &validator, changes_only, specs_only, json_output).await
    }
}

/// Validate all items.
async fn validate_all(
    openspec_root: &Path,
    validator: &Validator,
    changes_only: bool,
    specs_only: bool,
    json_output: bool,
) -> Result<()> {
    let mut reports = Vec::new();

    // Validate changes
    if !specs_only {
        let changes = discover_changes(openspec_root, false)?;
        for change_item in changes {
            let change = ChangeParser::parse_directory(&change_item.path)?;
            let report = validator.validate_change(&change);
            reports.push(report);
        }
    }

    // Validate specs
    if !changes_only {
        let specs = discover_specs(openspec_root)?;
        for spec_item in specs {
            let spec = parse_spec_file(&spec_item.path)?;
            let report = validator.validate_spec(&spec);
            reports.push(report);
        }
    }

    output_reports(&reports, json_output)
}

/// Validate a single item.
async fn validate_single(
    openspec_root: &Path,
    name: &str,
    validator: &Validator,
    json_output: bool,
) -> Result<()> {
    let item = find_item(openspec_root, name)
        .ok_or_else(|| anyhow::anyhow!("Item '{}' not found", name))?;

    let report = match item.item_type {
        ItemType::Spec => {
            let spec = parse_spec_file(&item.path)?;
            validator.validate_spec(&spec)
        }
        ItemType::Change | ItemType::Archive => {
            let change = ChangeParser::parse_directory(&item.path)?;
            validator.validate_change(&change)
        }
    };

    output_reports(&[report], json_output)
}

/// Parse a spec file into a Spec struct.
fn parse_spec_file(spec_dir: &Path) -> Result<Spec> {
    let spec_file = spec_dir.join("spec.md");
    let content = std::fs::read_to_string(&spec_file)?;

    let name = spec_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();

    let parser = MarkdownParser::new(&content);

    let purpose = parser
        .find_section("Purpose")
        .map(|s| s.content.clone())
        .unwrap_or_default();

    let mut spec = Spec::new(name, purpose);

    // Parse requirements from Requirements section
    if let Some(req_section) = parser.find_section("Requirements") {
        let requirements = RequirementBlockParser::parse(&req_section.content);
        for req in requirements {
            spec.add_requirement(req);
        }
    }

    Ok(spec)
}

/// Output validation reports.
fn output_reports(reports: &[ValidationReport], json_output: bool) -> Result<()> {
    if json_output {
        let output: Vec<_> = reports
            .iter()
            .map(|r| {
                json!({
                    "name": r.name,
                    "valid": r.valid,
                    "errorCount": r.error_count,
                    "warningCount": r.warning_count,
                    "issues": r.issues.iter().map(|i| {
                        json!({
                            "level": i.level.to_string(),
                            "path": i.path,
                            "message": i.message,
                            "suggestion": i.suggestion
                        })
                    }).collect::<Vec<_>>()
                })
            })
            .collect();

        println!("{}", serde_json::to_string_pretty(&output)?);
    } else {
        let mut passed = 0;
        let mut failed = 0;

        for report in reports {
            if report.valid {
                passed += 1;
            } else {
                failed += 1;
            }

            // Print report
            if report.valid && !report.has_issues() {
                println!("{} {}", "PASS".green(), report.name);
            } else if report.valid {
                println!(
                    "{} {} ({} warning{})",
                    "PASS".green(),
                    report.name,
                    report.warning_count,
                    if report.warning_count == 1 { "" } else { "s" }
                );
            } else {
                println!(
                    "{} {} ({} error{}, {} warning{})",
                    "FAIL".red(),
                    report.name,
                    report.error_count,
                    if report.error_count == 1 { "" } else { "s" },
                    report.warning_count,
                    if report.warning_count == 1 { "" } else { "s" }
                );
            }

            // Print issues
            for issue in &report.issues {
                let level_str = match issue.level {
                    ValidationLevel::Error => "ERROR".red().to_string(),
                    ValidationLevel::Warning => "WARN".yellow().to_string(),
                    ValidationLevel::Info => "INFO".blue().to_string(),
                };

                println!("  {} [{}] {}", level_str, issue.path.dimmed(), issue.message);

                if let Some(ref suggestion) = issue.suggestion {
                    println!("    {} {}", "hint:".cyan(), suggestion);
                }
            }
        }

        // Summary
        println!();
        if failed > 0 {
            println!(
                "Validation complete: {} passed, {} failed",
                passed.to_string().green(),
                failed.to_string().red()
            );
            std::process::exit(1);
        } else {
            println!(
                "Validation complete: {} passed",
                passed.to_string().green()
            );
        }
    }

    Ok(())
}
