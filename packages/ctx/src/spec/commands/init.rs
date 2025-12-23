//! Init command implementation.

use anyhow::Result;
use colored::Colorize;
use std::path::Path;

use crate::spec::configurators::{ClaudeConfigurator, CodexConfigurator, CopilotConfigurator, Configurator};
use crate::spec::templates;
use crate::spec::utils::interactive::{AiTool, ToolSelector};
use crate::spec::utils::write_file;

/// Initialize OpenSpec directory structure.
pub async fn init(path: &Path, tools_str: Option<&str>, non_interactive: bool) -> Result<()> {
    let root = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());

    // Check if already initialized
    let openspec_dir = root.join("openspec");
    if openspec_dir.exists() {
        println!(
            "{} OpenSpec already initialized at {}",
            "Note:".yellow(),
            openspec_dir.display()
        );
        return Ok(());
    }

    println!("Initializing OpenSpec in {}...", root.display());

    // Create directory structure
    std::fs::create_dir_all(openspec_dir.join("specs"))?;
    std::fs::create_dir_all(openspec_dir.join("changes"))?;
    std::fs::create_dir_all(openspec_dir.join("changes/archive"))?;

    // Create project.md
    let project_content = templates::project_md();
    write_file(&openspec_dir.join("project.md"), &project_content)?;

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

    // Create AGENTS.md
    let agents_content = templates::agents_md();
    write_file(&openspec_dir.join("AGENTS.md"), &agents_content)?;

    println!();
    println!("{} OpenSpec initialized successfully!", "✓".green());
    println!();
    println!("Next steps:");
    println!("  1. Create your first spec in openspec/specs/");
    println!("  2. Use 'ctx spec list --specs' to view specs");
    println!("  3. Use 'ctx spec validate' to validate structure");

    Ok(())
}
