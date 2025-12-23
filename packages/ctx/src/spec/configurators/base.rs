//! Base trait for configurators.

use anyhow::Result;
use std::path::Path;

/// Trait for AI tool configurators.
pub trait Configurator {
    /// Get the tool name.
    fn name(&self) -> &'static str;

    /// Check if this tool is already installed/configured.
    fn is_installed(&self, project_root: &Path) -> bool;

    /// Install/configure the tool.
    fn install(&self, project_root: &Path) -> Result<()>;

    /// Uninstall/remove the tool configuration.
    fn uninstall(&self, project_root: &Path) -> Result<()>;
}
