//! Update command implementation.

use anyhow::Result;
use colored::Colorize;
use serde_json::json;
use std::path::Path;

use crate::spec::configurators::{ClaudeConfigurator, CodexConfigurator, CopilotConfigurator, Configurator};
use crate::spec::templates;
use crate::spec::utils::{find_openspec_root, write_file};

/// Update AI tool instruction files.
pub async fn update(path: &Path, json_output: bool) -> Result<()> {
    let openspec_root =
        find_openspec_root(path).ok_or_else(|| anyhow::anyhow!("No openspec directory found"))?;

    let project_root = openspec_root
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Invalid openspec directory structure"))?;

    let mut updated = Vec::new();

    // Update AGENTS.md
    let agents_content = templates::agents_md();
    write_file(&openspec_root.join("AGENTS.md"), &agents_content)?;
    updated.push("AGENTS.md");

    // Check which tools are configured and update them
    let claude = ClaudeConfigurator;
    if claude.is_installed(project_root) {
        claude.install(project_root)?;
        updated.push("Claude Code");
    }

    let copilot = CopilotConfigurator;
    if copilot.is_installed(project_root) {
        copilot.install(project_root)?;
        updated.push("GitHub Copilot");
    }

    let codex = CodexConfigurator;
    if codex.is_installed(project_root) {
        codex.install(project_root)?;
        updated.push("OpenAI Codex");
    }

    if json_output {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "updated": updated,
                "openspecRoot": openspec_root.display().to_string()
            }))?
        );
    } else {
        println!("{} Updated instruction files:", "✓".green());
        for item in &updated {
            println!("  - {}", item);
        }
    }

    Ok(())
}
