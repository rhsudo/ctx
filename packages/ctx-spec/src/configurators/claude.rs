//! Claude Code configurator.

use anyhow::Result;
use std::path::Path;

use super::Configurator;
use crate::templates;
use crate::utils::write_file;

/// Configurator for Claude Code.
pub struct ClaudeConfigurator;

impl Configurator for ClaudeConfigurator {
    fn name(&self) -> &'static str {
        "Claude Code"
    }

    fn is_installed(&self, project_root: &Path) -> bool {
        project_root.join(".claude/commands").exists()
    }

    fn install(&self, project_root: &Path) -> Result<()> {
        let commands_dir = project_root.join(".claude/commands");

        // Create proposal command
        write_file(
            &commands_dir.join("spec-proposal.md"),
            &templates::claude_proposal_command(),
        )?;

        // Create apply command
        write_file(
            &commands_dir.join("spec-apply.md"),
            &templates::claude_apply_command(),
        )?;

        // Create archive command
        write_file(
            &commands_dir.join("spec-archive.md"),
            &templates::claude_archive_command(),
        )?;

        // Clean up legacy openspec- files
        let _ = std::fs::remove_file(commands_dir.join("openspec-proposal.md"));
        let _ = std::fs::remove_file(commands_dir.join("openspec-apply.md"));
        let _ = std::fs::remove_file(commands_dir.join("openspec-archive.md"));

        Ok(())
    }

    fn uninstall(&self, project_root: &Path) -> Result<()> {
        let commands_dir = project_root.join(".claude/commands");

        // Remove spec commands
        let _ = std::fs::remove_file(commands_dir.join("spec-proposal.md"));
        let _ = std::fs::remove_file(commands_dir.join("spec-apply.md"));
        let _ = std::fs::remove_file(commands_dir.join("spec-archive.md"));

        // Also remove legacy openspec- files if present
        let _ = std::fs::remove_file(commands_dir.join("openspec-proposal.md"));
        let _ = std::fs::remove_file(commands_dir.join("openspec-apply.md"));
        let _ = std::fs::remove_file(commands_dir.join("openspec-archive.md"));

        Ok(())
    }
}
