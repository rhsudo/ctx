//! GitHub Copilot configurator.

use anyhow::Result;
use std::path::Path;

use super::Configurator;
use crate::spec::templates;
use crate::spec::utils::write_file;

/// Configurator for GitHub Copilot.
pub struct CopilotConfigurator;

const OPENSPEC_MARKER_START: &str = "<!-- OPENSPEC:START -->";
const OPENSPEC_MARKER_END: &str = "<!-- OPENSPEC:END -->";

impl Configurator for CopilotConfigurator {
    fn name(&self) -> &'static str {
        "GitHub Copilot"
    }

    fn is_installed(&self, project_root: &Path) -> bool {
        let instructions_file = project_root.join(".github/copilot-instructions.md");
        if !instructions_file.exists() {
            return false;
        }

        // Check if OpenSpec section exists
        let content = std::fs::read_to_string(&instructions_file).unwrap_or_default();
        content.contains(OPENSPEC_MARKER_START)
    }

    fn install(&self, project_root: &Path) -> Result<()> {
        let instructions_file = project_root.join(".github/copilot-instructions.md");

        let openspec_section = templates::copilot_instructions();

        if instructions_file.exists() {
            let mut content = std::fs::read_to_string(&instructions_file)?;

            // Check if already has OpenSpec section
            if let (Some(start), Some(end)) = (
                content.find(OPENSPEC_MARKER_START),
                content.find(OPENSPEC_MARKER_END),
            ) {
                // Replace existing section
                let end_pos = end + OPENSPEC_MARKER_END.len();
                content.replace_range(start..end_pos, &openspec_section);
            } else {
                // Append section
                content.push_str("\n\n");
                content.push_str(&openspec_section);
            }

            std::fs::write(&instructions_file, content)?;
        } else {
            // Create new file with OpenSpec section
            write_file(
                &instructions_file,
                &format!(
                    "# Copilot Instructions\n\n{}\n",
                    openspec_section
                ),
            )?;
        }

        Ok(())
    }

    fn uninstall(&self, project_root: &Path) -> Result<()> {
        let instructions_file = project_root.join(".github/copilot-instructions.md");

        if instructions_file.exists() {
            let content = std::fs::read_to_string(&instructions_file)?;

            if let (Some(start), Some(end)) = (
                content.find(OPENSPEC_MARKER_START),
                content.find(OPENSPEC_MARKER_END),
            ) {
                let end_pos = end + OPENSPEC_MARKER_END.len();
                let mut new_content = content[..start].to_string();
                new_content.push_str(&content[end_pos..]);

                // Clean up extra newlines
                let cleaned = new_content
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
        }

        Ok(())
    }
}
