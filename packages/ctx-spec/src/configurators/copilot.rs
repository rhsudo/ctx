//! GitHub Copilot configurator.

use anyhow::Result;
use std::path::Path;

use super::Configurator;
use crate::templates;
use crate::utils::write_file;

/// Configurator for GitHub Copilot.
pub struct CopilotConfigurator;

const SPEC_MARKER_START: &str = "<!-- SPEC:START -->";
const SPEC_MARKER_END: &str = "<!-- SPEC:END -->";
// Legacy markers for backwards compatibility
const LEGACY_MARKER_START: &str = "<!-- OPENSPEC:START -->";
const LEGACY_MARKER_END: &str = "<!-- OPENSPEC:END -->";

impl Configurator for CopilotConfigurator {
    fn name(&self) -> &'static str {
        "GitHub Copilot"
    }

    fn is_installed(&self, project_root: &Path) -> bool {
        let instructions_file = project_root.join(".github/copilot-instructions.md");
        if !instructions_file.exists() {
            return false;
        }

        // Check if spec section exists (new or legacy)
        let content = std::fs::read_to_string(&instructions_file).unwrap_or_default();
        content.contains(SPEC_MARKER_START) || content.contains(LEGACY_MARKER_START)
    }

    fn install(&self, project_root: &Path) -> Result<()> {
        let instructions_file = project_root.join(".github/copilot-instructions.md");

        let spec_section = templates::copilot_instructions();

        if instructions_file.exists() {
            let mut content = std::fs::read_to_string(&instructions_file)?;

            // Remove legacy section first if it exists
            if let (Some(start), Some(end)) = (
                content.find(LEGACY_MARKER_START),
                content.find(LEGACY_MARKER_END),
            ) {
                let end_pos = end + LEGACY_MARKER_END.len();
                content.replace_range(start..end_pos, "");
            }

            // Check if already has new spec section
            if let (Some(start), Some(end)) = (
                content.find(SPEC_MARKER_START),
                content.find(SPEC_MARKER_END),
            ) {
                // Replace existing section
                let end_pos = end + SPEC_MARKER_END.len();
                content.replace_range(start..end_pos, &spec_section);
            } else {
                // Append section
                content.push_str("\n\n");
                content.push_str(&spec_section);
            }

            std::fs::write(&instructions_file, content)?;
        } else {
            // Create new file with spec section
            write_file(
                &instructions_file,
                &format!(
                    "# Copilot Instructions\n\n{}\n",
                    spec_section
                ),
            )?;
        }

        Ok(())
    }

    fn uninstall(&self, project_root: &Path) -> Result<()> {
        let instructions_file = project_root.join(".github/copilot-instructions.md");

        if instructions_file.exists() {
            let mut content = std::fs::read_to_string(&instructions_file)?;

            // Remove new spec section
            if let (Some(start), Some(end)) = (
                content.find(SPEC_MARKER_START),
                content.find(SPEC_MARKER_END),
            ) {
                let end_pos = end + SPEC_MARKER_END.len();
                content.replace_range(start..end_pos, "");
            }

            // Also remove legacy section if present
            if let (Some(start), Some(end)) = (
                content.find(LEGACY_MARKER_START),
                content.find(LEGACY_MARKER_END),
            ) {
                let end_pos = end + LEGACY_MARKER_END.len();
                content.replace_range(start..end_pos, "");
            }

            // Clean up extra newlines
            let cleaned = content
                .lines()
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_string();

            if cleaned.is_empty() || cleaned == "# Copilot Instructions" {
                // Remove the file if it's empty
                std::fs::remove_file(&instructions_file)?;
            } else {
                std::fs::write(&instructions_file, cleaned)?;
            }
        }

        Ok(())
    }
}
