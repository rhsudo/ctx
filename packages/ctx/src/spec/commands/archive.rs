//! Archive command implementation.

use anyhow::{Context, Result};
use chrono::Local;
use colored::Colorize;
use dialoguer::{theme::ColorfulTheme, Confirm};
use serde_json::json;
use std::path::Path;

use crate::spec::parsers::ChangeParser;
use crate::spec::schema::DeltaOperation;
use crate::spec::utils::{find_change, find_openspec_root};
use crate::spec::validation::Validator;

/// Archive a completed change.
pub async fn archive(
    path: &Path,
    name: &str,
    skip_specs: bool,
    yes: bool,
    json_output: bool,
) -> Result<()> {
    let openspec_root =
        find_openspec_root(path).ok_or_else(|| anyhow::anyhow!("No openspec directory found"))?;

    // Find the change
    let change_item = find_change(&openspec_root, name)
        .ok_or_else(|| anyhow::anyhow!("Change '{}' not found", name))?;

    // Parse the change
    let change = ChangeParser::parse_directory(&change_item.path)?;

    // Validate before archiving
    let validator = Validator::new();
    let report = validator.validate_change(&change);

    if !report.valid {
        if json_output {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "error": "Validation failed",
                    "issues": report.issues.iter().filter(|i| i.is_error()).map(|i| {
                        json!({
                            "path": i.path,
                            "message": i.message
                        })
                    }).collect::<Vec<_>>()
                }))?
            );
        } else {
            println!(
                "{} Change has validation errors. Fix them before archiving.",
                "Error:".red()
            );
            for issue in report.errors() {
                println!("  - [{}] {}", issue.path, issue.message);
            }
        }
        std::process::exit(1);
    }

    // Confirm archival
    if !yes {
        println!("Change: {}", change.title.as_deref().unwrap_or(&change.id));
        println!("Deltas: {}", change.delta_count());
        println!("Tasks:  {}", change.task_progress());
        println!();

        if !skip_specs {
            println!("This will:");
            println!("  1. Merge {} delta(s) into specs", change.delta_count());
            println!("  2. Move change to archive");
        } else {
            println!("This will:");
            println!("  1. Move change to archive (skipping spec merges)");
        }
        println!();

        let confirmed = Confirm::with_theme(&ColorfulTheme::default())
            .with_prompt("Proceed with archival?")
            .default(true)
            .interact()?;

        if !confirmed {
            println!("Archival cancelled.");
            return Ok(());
        }
    }

    // Apply deltas to specs (unless skip_specs)
    if !skip_specs {
        for delta in &change.deltas {
            apply_delta(&openspec_root, delta)?;
        }
    }

    // Create archive directory with date prefix
    let date = Local::now().format("%Y-%m-%d");
    let archive_name = format!("{}-{}", date, change.id);
    let archive_dir = openspec_root.join("changes/archive").join(&archive_name);

    // Move the change directory
    std::fs::rename(&change_item.path, &archive_dir)
        .with_context(|| "Failed to move change to archive")?;

    if json_output {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "archived": archive_name,
                "deltasApplied": if skip_specs { 0 } else { change.delta_count() },
                "archivePath": archive_dir.display().to_string()
            }))?
        );
    } else {
        println!(
            "{} Archived change as '{}'",
            "✓".green(),
            archive_name
        );
        if !skip_specs {
            println!("  Applied {} delta(s) to specs", change.delta_count());
        }
    }

    Ok(())
}

/// Apply a delta to its target spec.
fn apply_delta(
    openspec_root: &Path,
    delta: &crate::spec::schema::Delta,
) -> Result<()> {
    let spec_dir = openspec_root.join("specs").join(&delta.spec);
    let spec_file = spec_dir.join("spec.md");

    // Create spec if it doesn't exist (for ADDED deltas)
    if !spec_file.exists() {
        if delta.operation == DeltaOperation::Added {
            std::fs::create_dir_all(&spec_dir)?;
            let initial_content = format!(
                "# {}\n\n## Purpose\n\n[Purpose description]\n\n## Requirements\n\n",
                delta.spec
            );
            std::fs::write(&spec_file, initial_content)?;
        } else {
            return Err(anyhow::anyhow!(
                "Spec '{}' does not exist and delta is not ADDED",
                delta.spec
            ));
        }
    }

    let mut content = std::fs::read_to_string(&spec_file)?;

    match delta.operation {
        DeltaOperation::Added => {
            // Append requirements to the end of the file
            for req in &delta.requirements {
                content.push_str(&format!("\n### {}\n\n", req.text));
                for scenario in &req.scenarios {
                    if let Some(ref title) = scenario.title {
                        content.push_str(&format!("#### Scenario: {}\n", title));
                    } else {
                        content.push_str("#### Scenario:\n");
                    }
                    content.push_str(&scenario.raw_text);
                    content.push_str("\n\n");
                }
            }
        }
        DeltaOperation::Modified => {
            // Replace matching requirements
            for req in &delta.requirements {
                // Find and replace the requirement by matching the header
                // This is a simplified version - real impl would use more robust matching
                let search_pattern = format!("### {}", extract_first_line(&req.text));
                if let Some(pos) = content.find(&search_pattern) {
                    // Find the end of this requirement section (next ### or end of file)
                    let end_pos = content[pos + 1..]
                        .find("\n### ")
                        .map(|p| pos + 1 + p)
                        .unwrap_or(content.len());

                    let mut new_section = format!("### {}\n\n", req.text);
                    for scenario in &req.scenarios {
                        if let Some(ref title) = scenario.title {
                            new_section.push_str(&format!("#### Scenario: {}\n", title));
                        } else {
                            new_section.push_str("#### Scenario:\n");
                        }
                        new_section.push_str(&scenario.raw_text);
                        new_section.push_str("\n\n");
                    }

                    content.replace_range(pos..end_pos, &new_section);
                }
            }
        }
        DeltaOperation::Removed => {
            // Remove matching requirement
            if let Some(ref removed_ref) = delta.removed_ref {
                let search_pattern = format!("### {}", removed_ref);
                if let Some(pos) = content.find(&search_pattern) {
                    let end_pos = content[pos + 1..]
                        .find("\n### ")
                        .map(|p| pos + 1 + p)
                        .unwrap_or(content.len());
                    content.replace_range(pos..end_pos, "");
                }
            }
        }
        DeltaOperation::Renamed => {
            // Rename requirement header
            if let (Some(from), Some(to)) = (&delta.from, &delta.to) {
                content = content.replace(&format!("### {}", from), &format!("### {}", to));
            }
        }
    }

    std::fs::write(&spec_file, content)?;
    Ok(())
}

/// Extract the first line from text for matching.
fn extract_first_line(text: &str) -> &str {
    text.lines().next().unwrap_or(text)
}
