//! List command implementation.

use anyhow::Result;
use colored::Colorize;
use serde_json::json;
use std::path::Path;

use crate::spec::parsers::ChangeParser;
use crate::spec::utils::{discover_changes, discover_specs, find_openspec_root, ItemType};

/// List changes or specs.
pub async fn list(path: &Path, show_specs: bool, include_archive: bool, json: bool) -> Result<()> {
    let openspec_root =
        find_openspec_root(path).ok_or_else(|| anyhow::anyhow!("No openspec directory found"))?;

    if show_specs {
        list_specs(&openspec_root, json).await
    } else {
        list_changes(&openspec_root, include_archive, json).await
    }
}

/// List all specs.
async fn list_specs(openspec_root: &Path, json: bool) -> Result<()> {
    let specs = discover_specs(openspec_root)?;

    if json {
        let items: Vec<_> = specs
            .iter()
            .map(|s| {
                // Count requirements by reading the spec file
                let spec_file = s.path.join("spec.md");
                let req_count = if spec_file.exists() {
                    let content = std::fs::read_to_string(&spec_file).unwrap_or_default();
                    // Simple count of ### headings that contain SHALL/MUST
                    content
                        .lines()
                        .filter(|l| {
                            l.starts_with("###")
                                && (l.to_uppercase().contains("SHALL")
                                    || l.to_uppercase().contains("MUST"))
                        })
                        .count()
                } else {
                    0
                };

                json!({
                    "name": s.name,
                    "path": s.path.display().to_string(),
                    "requirementCount": req_count
                })
            })
            .collect();

        println!("{}", serde_json::to_string_pretty(&items)?);
    } else {
        if specs.is_empty() {
            println!("No specs found.");
            return Ok(());
        }

        println!("{}", "Specs:".bold());
        for spec in specs {
            // Count requirements
            let spec_file = spec.path.join("spec.md");
            let req_count = if spec_file.exists() {
                let content = std::fs::read_to_string(&spec_file).unwrap_or_default();
                content
                    .lines()
                    .filter(|l| {
                        l.starts_with("###")
                            && (l.to_uppercase().contains("SHALL")
                                || l.to_uppercase().contains("MUST"))
                    })
                    .count()
            } else {
                0
            };

            println!(
                "  {} {} requirement{}",
                spec.name.cyan(),
                req_count,
                if req_count == 1 { "" } else { "s" }
            );
        }
    }

    Ok(())
}

/// List all changes.
async fn list_changes(openspec_root: &Path, include_archive: bool, json: bool) -> Result<()> {
    let changes = discover_changes(openspec_root, include_archive)?;

    if json {
        let items: Vec<_> = changes
            .iter()
            .map(|c| {
                // Parse tasks for progress
                let tasks_file = c.path.join("tasks.md");
                let (completed, total) = if tasks_file.exists() {
                    let content = std::fs::read_to_string(&tasks_file).unwrap_or_default();
                    let tasks = ChangeParser::parse_tasks(&content);
                    let completed = tasks.iter().filter(|t| t.is_completed()).count();
                    (completed, tasks.len())
                } else {
                    (0, 0)
                };

                json!({
                    "name": c.name,
                    "path": c.path.display().to_string(),
                    "type": match c.item_type {
                        ItemType::Change => "change",
                        ItemType::Archive => "archive",
                        ItemType::Spec => "spec",
                    },
                    "tasks": {
                        "completed": completed,
                        "total": total
                    }
                })
            })
            .collect();

        println!("{}", serde_json::to_string_pretty(&items)?);
    } else {
        if changes.is_empty() {
            println!("No changes found.");
            return Ok(());
        }

        println!("{}", "Changes:".bold());
        for change in changes {
            // Parse tasks for progress
            let tasks_file = change.path.join("tasks.md");
            let progress = if tasks_file.exists() {
                let content = std::fs::read_to_string(&tasks_file).unwrap_or_default();
                let tasks = ChangeParser::parse_tasks(&content);
                let completed = tasks.iter().filter(|t| t.is_completed()).count();
                format!("{}/{} tasks", completed, tasks.len())
            } else {
                "0/0 tasks".to_string()
            };

            let prefix = match change.item_type {
                ItemType::Archive => "(archived) ".dimmed().to_string(),
                _ => String::new(),
            };

            println!(
                "  {}{} {}",
                prefix,
                change.name.cyan(),
                progress.dimmed()
            );
        }
    }

    Ok(())
}
