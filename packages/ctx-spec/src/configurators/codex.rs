//! OpenAI Codex configurator.

use anyhow::Result;
use std::path::{Path, PathBuf};

use super::Configurator;
use crate::templates;
use crate::utils::write_file;

/// Configurator for OpenAI Codex.
pub struct CodexConfigurator;

impl CodexConfigurator {
    /// Get the Codex prompts directory.
    fn prompts_dir() -> PathBuf {
        // Check CODEX_HOME first
        if let Ok(codex_home) = std::env::var("CODEX_HOME") {
            return PathBuf::from(codex_home).join("prompts");
        }

        // Default to ~/.codex/prompts using HOME env var
        std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(".codex/prompts")
    }
}

impl Configurator for CodexConfigurator {
    fn name(&self) -> &'static str {
        "OpenAI Codex"
    }

    fn is_installed(&self, _project_root: &Path) -> bool {
        let prompts_dir = Self::prompts_dir();
        // Check for new or legacy files
        prompts_dir.join("spec-proposal.md").exists()
            || prompts_dir.join("openspec-proposal.md").exists()
    }

    fn install(&self, _project_root: &Path) -> Result<()> {
        let prompts_dir = Self::prompts_dir();

        // Create proposal prompt
        write_file(
            &prompts_dir.join("spec-proposal.md"),
            &templates::codex_proposal_prompt(),
        )?;

        // Create apply prompt
        write_file(
            &prompts_dir.join("spec-apply.md"),
            &templates::codex_apply_prompt(),
        )?;

        // Create archive prompt
        write_file(
            &prompts_dir.join("spec-archive.md"),
            &templates::codex_archive_prompt(),
        )?;

        // Clean up legacy openspec- files
        let _ = std::fs::remove_file(prompts_dir.join("openspec-proposal.md"));
        let _ = std::fs::remove_file(prompts_dir.join("openspec-apply.md"));
        let _ = std::fs::remove_file(prompts_dir.join("openspec-archive.md"));

        Ok(())
    }

    fn uninstall(&self, _project_root: &Path) -> Result<()> {
        let prompts_dir = Self::prompts_dir();

        // Remove spec prompts
        let _ = std::fs::remove_file(prompts_dir.join("spec-proposal.md"));
        let _ = std::fs::remove_file(prompts_dir.join("spec-apply.md"));
        let _ = std::fs::remove_file(prompts_dir.join("spec-archive.md"));

        // Also remove legacy openspec- files if present
        let _ = std::fs::remove_file(prompts_dir.join("openspec-proposal.md"));
        let _ = std::fs::remove_file(prompts_dir.join("openspec-apply.md"));
        let _ = std::fs::remove_file(prompts_dir.join("openspec-archive.md"));

        Ok(())
    }
}
