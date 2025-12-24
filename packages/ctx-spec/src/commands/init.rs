//! Init command implementation.

use anyhow::Result;
use colored::Colorize;
use std::path::Path;

use crate::configurators::{ClaudeConfigurator, CodexConfigurator, CopilotConfigurator, Configurator};
use crate::templates;
use crate::utils::interactive::{AiTool, ToolSelector};
use crate::utils::write_file;

/// Check if a file's content matches the default template (normalized).
fn is_default_content(path: &Path, default_content: &str) -> bool {
    if let Ok(existing) = std::fs::read_to_string(path) {
        // Normalize whitespace for comparison
        let existing_normalized: String = existing.split_whitespace().collect();
        let default_normalized: String = default_content.split_whitespace().collect();
        existing_normalized == default_normalized
    } else {
        false
    }
}

/// Initialize .spec/ directory structure.
pub async fn init(path: &Path, tools_str: Option<&str>, non_interactive: bool) -> Result<()> {
    let root = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());

    let spec_dir = root.join(".spec");
    let legacy_dir = root.join("openspec");

    // Check for legacy directory
    if legacy_dir.exists() && !spec_dir.exists() {
        println!(
            "{} Legacy openspec/ directory found. Consider renaming to .spec/",
            "Note:".yellow()
        );
        return Ok(());
    }

    let is_reinit = spec_dir.exists();

    if is_reinit {
        println!("Updating spec directory in {}...", root.display());
    } else {
        println!("Initializing spec directory in {}...", root.display());
    }

    // Create directory structure (idempotent)
    std::fs::create_dir_all(spec_dir.join("specs"))?;
    std::fs::create_dir_all(spec_dir.join("changes"))?;
    std::fs::create_dir_all(spec_dir.join("changes/archive"))?;

    // Handle project.md - preserve if customized
    let project_path = spec_dir.join("project.md");
    let project_content = templates::project_md();
    if project_path.exists() {
        if is_default_content(&project_path, &project_content) {
            // It's the default template, safe to overwrite
            write_file(&project_path, &project_content)?;
        } else {
            // Customized, preserve it
            println!("  {} project.md preserved (customized)", "→".cyan());
        }
    } else {
        write_file(&project_path, &project_content)?;
    }

    // Determine tools to configure
    let tools = if let Some(tools_arg) = tools_str {
        ToolSelector::parse_tools_string(tools_arg)
    } else if non_interactive {
        // Default to all tools in non-interactive mode
        AiTool::all()
    } else {
        // Interactive selection
        ToolSelector::select_tools(&[])?
    };

    // Configure selected tools
    for tool in &tools {
        match tool {
            AiTool::ClaudeCode => {
                let configurator = ClaudeConfigurator;
                configurator.install(&root)?;
                println!("  {} Claude Code configured", "✓".green());
            }
            AiTool::Copilot => {
                let configurator = CopilotConfigurator;
                configurator.install(&root)?;
                println!("  {} GitHub Copilot configured", "✓".green());
            }
            AiTool::Codex => {
                let configurator = CodexConfigurator;
                configurator.install(&root)?;
                println!("  {} OpenAI Codex configured", "✓".green());
            }
        }
    }

    // Always update AGENTS.md (it's the core prompts that need updating)
    let agents_content = templates::agents_md();
    write_file(&spec_dir.join("AGENTS.md"), &agents_content)?;
    if is_reinit {
        println!("  {} AGENTS.md updated", "✓".green());
    }

    println!();
    if is_reinit {
        println!("{} Spec directory updated successfully!", "✓".green());
    } else {
        println!("{} Spec directory initialized successfully!", "✓".green());
        println!();
        println!("Next steps:");
        println!("  1. Create your first spec in .spec/specs/");
        println!("  2. Use 'ctx spec list --specs' to view specs");
        println!("  3. Use 'ctx spec validate' to validate structure");
    }

    Ok(())
}
