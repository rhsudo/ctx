//! Show command implementation.

use anyhow::{Context, Result};
use colored::Colorize;
use serde_json::json;
use std::path::Path;

use crate::spec::parsers::{ChangeParser, MarkdownParser, RequirementBlockParser};
use crate::spec::schema::DeltaOperation;
use crate::spec::utils::{find_change, find_item, find_openspec_root, find_spec, ItemType};

/// Show details of a change or spec.
pub async fn show(
    path: &Path,
    name: &str,
    item_type: Option<&str>,
    deltas_only: bool,
    requirements_only: bool,
    json: bool,
) -> Result<()> {
    let openspec_root =
        find_openspec_root(path).ok_or_else(|| anyhow::anyhow!("No openspec directory found"))?;

    // Determine what to show
    let item = if item_type == Some("spec") {
        find_spec(&openspec_root, name)
    } else if item_type == Some("change") {
        find_change(&openspec_root, name)
    } else {
        find_item(&openspec_root, name)
    };

    let item = item.ok_or_else(|| anyhow::anyhow!("Item '{}' not found", name))?;

    match item.item_type {
        ItemType::Spec => show_spec(&item.path, &item.name, requirements_only, json).await,
        ItemType::Change | ItemType::Archive => {
            show_change(&item.path, &item.name, deltas_only, json).await
        }
    }
}

/// Show a spec's details.
async fn show_spec(path: &Path, name: &str, requirements_only: bool, json: bool) -> Result<()> {
    let spec_file = path.join("spec.md");
    let content =
        std::fs::read_to_string(&spec_file).with_context(|| "Failed to read spec file")?;

    let parser = MarkdownParser::new(&content);
    let purpose = parser
        .find_section("Purpose")
        .map(|s| s.content.clone())
        .unwrap_or_default();

    // Parse requirements
    let requirements = if let Some(req_section) = parser.find_section("Requirements") {
        RequirementBlockParser::parse(&req_section.content)
    } else {
        Vec::new()
    };

    if json {
        let output = if requirements_only {
            json!({
                "name": name,
                "requirements": requirements.iter().map(|r| {
                    json!({
                        "text": r.text,
                        "scenarioCount": r.scenarios.len(),
                        "scenarios": r.scenarios.iter().map(|s| {
                            json!({
                                "title": s.title,
                                "rawText": s.raw_text
                            })
                        }).collect::<Vec<_>>()
                    })
                }).collect::<Vec<_>>()
            })
        } else {
            json!({
                "name": name,
                "purpose": purpose,
                "requirementCount": requirements.len(),
                "requirements": requirements.iter().map(|r| {
                    json!({
                        "text": r.text,
                        "scenarioCount": r.scenarios.len()
                    })
                }).collect::<Vec<_>>()
            })
        };
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else if requirements_only {
        println!("{}", format!("Requirements for {}", name).bold());
        println!();
        for (i, req) in requirements.iter().enumerate() {
            println!(
                "{}. {}",
                (i + 1).to_string().cyan(),
                req.text
            );
            if !req.scenarios.is_empty() {
                println!(
                    "   {} scenario{}",
                    req.scenarios.len(),
                    if req.scenarios.len() == 1 { "" } else { "s" }
                );
            }
        }
    } else {
        println!("{}", format!("Spec: {}", name).bold());
        println!();

        println!("{}", "Purpose:".bold());
        println!("{}", purpose);
        println!();

        println!(
            "{} ({} requirement{})",
            "Requirements:".bold(),
            requirements.len(),
            if requirements.len() == 1 { "" } else { "s" }
        );
        for (i, req) in requirements.iter().enumerate() {
            println!(
                "  {}. {}",
                (i + 1).to_string().cyan(),
                truncate(&req.text, 80)
            );
        }
    }

    Ok(())
}

/// Show a change's details.
async fn show_change(path: &Path, name: &str, deltas_only: bool, json: bool) -> Result<()> {
    let change = ChangeParser::parse_directory(path)?;

    if json {
        let output = if deltas_only {
            json!({
                "id": change.id,
                "title": change.title,
                "deltaCount": change.delta_count(),
                "deltas": change.deltas.iter().map(|d| {
                    let mut delta_json = json!({
                        "spec": d.spec,
                        "operation": d.operation.to_string(),
                        "description": d.description,
                    });

                    if !d.requirements.is_empty() {
                        delta_json["requirements"] = json!(d.requirements.iter().map(|r| {
                            json!({
                                "text": r.text,
                                "scenarios": r.scenarios.iter().map(|s| {
                                    json!({ "rawText": s.raw_text })
                                }).collect::<Vec<_>>()
                            })
                        }).collect::<Vec<_>>());
                    }

                    if let Some(ref r) = d.removed_ref {
                        delta_json["removedRef"] = json!(r);
                    }

                    if let (Some(ref from), Some(ref to)) = (&d.from, &d.to) {
                        delta_json["from"] = json!(from);
                        delta_json["to"] = json!(to);
                    }

                    delta_json
                }).collect::<Vec<_>>()
            })
        } else {
            json!({
                "id": change.id,
                "title": change.title,
                "why": change.why,
                "whatChanges": change.what_changes,
                "deltaCount": change.delta_count(),
                "taskProgress": change.task_progress(),
                "deltas": change.deltas.iter().map(|d| {
                    json!({
                        "spec": d.spec,
                        "operation": d.operation.to_string(),
                        "description": d.description
                    })
                }).collect::<Vec<_>>()
            })
        };
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else if deltas_only {
        println!("{}", format!("Deltas for {}", name).bold());
        println!();

        for delta in &change.deltas {
            let op_color = match delta.operation {
                DeltaOperation::Added => "ADDED".green(),
                DeltaOperation::Modified => "MODIFIED".yellow(),
                DeltaOperation::Removed => "REMOVED".red(),
                DeltaOperation::Renamed => "RENAMED".blue(),
            };

            println!("[{}] {} {}", op_color, delta.spec.cyan(), delta.description);

            for req in &delta.requirements {
                println!("  - {}", truncate(&req.text, 70));
            }
        }
    } else {
        let title = change.title.as_deref().unwrap_or(&change.id);
        println!("{}", format!("Change: {}", title).bold());
        println!();

        println!("{}", "Why:".bold());
        println!("{}", change.why);
        println!();

        println!("{}", "What Changes:".bold());
        println!("{}", change.what_changes);
        println!();

        println!(
            "{} ({} delta{}, {} tasks)",
            "Progress:".bold(),
            change.delta_count(),
            if change.delta_count() == 1 { "" } else { "s" },
            change.task_progress()
        );
        println!();

        println!("{}", "Deltas:".bold());
        for delta in &change.deltas {
            let op_color = match delta.operation {
                DeltaOperation::Added => "+".green(),
                DeltaOperation::Modified => "~".yellow(),
                DeltaOperation::Removed => "-".red(),
                DeltaOperation::Renamed => ">".blue(),
            };

            println!("  {} [{}] {}", op_color, delta.spec.cyan(), delta.description);
        }
    }

    Ok(())
}

fn truncate(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}...", &s[..max_len - 3])
    }
}
