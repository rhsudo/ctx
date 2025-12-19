//! Plugin discovery and metadata extraction for ctx
//!
//! This module implements Git-style plugin discovery, where binaries named `ctx-*`
//! in the system PATH are automatically discovered and made available as subcommands.

use std::path::PathBuf;
use tracing::{debug, warn};

/// Plugin metadata extracted from a discovered binary
#[derive(Debug, Clone)]
pub struct Plugin {
    /// Plugin name (e.g., "symbols" for ctx-symbols)
    pub name: String,
    /// Full path to the plugin binary
    pub path: PathBuf,
    /// Whether this is an MCP server plugin
    pub is_mcp_server: bool,
}

impl Plugin {
    /// Create a plugin from a path
    pub fn from_path(path: PathBuf) -> Option<Self> {
        let file_name = path.file_name()?.to_str()?;

        // Extract plugin name from "ctx-<name>" or "ctx-<name>-mcp"
        if !file_name.starts_with("ctx-") {
            return None;
        }

        let name_part = file_name.strip_prefix("ctx-")?;

        // Check if this is an MCP server plugin
        let (name, is_mcp_server) = if let Some(base_name) = name_part.strip_suffix("-mcp") {
            (base_name.to_string(), true)
        } else {
            (name_part.to_string(), false)
        };

        // Skip if the binary is not executable
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let metadata = std::fs::metadata(&path).ok()?;
            let permissions = metadata.permissions();
            if permissions.mode() & 0o111 == 0 {
                return None;
            }
        }

        Some(Plugin {
            name,
            path,
            is_mcp_server,
        })
    }
}

/// Discover all ctx plugins in the system PATH
pub fn discover_plugins() -> Vec<Plugin> {
    let mut plugins = Vec::new();

    // Get PATH environment variable
    let path_var = match std::env::var_os("PATH") {
        Some(p) => p,
        None => {
            warn!("PATH environment variable not set");
            return plugins;
        }
    };

    // Split PATH and search each directory
    for dir in std::env::split_paths(&path_var) {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                if let Some(plugin) = Plugin::from_path(entry.path()) {
                    debug!("Discovered plugin: {} at {:?}", plugin.name, plugin.path);
                    plugins.push(plugin);
                }
            }
        }
    }

    plugins
}

/// Discover non-MCP plugins only (command-line tools)
pub fn discover_command_plugins() -> Vec<Plugin> {
    discover_plugins()
        .into_iter()
        .filter(|p| !p.is_mcp_server)
        .collect()
}

/// Discover MCP server plugins only
pub fn discover_mcp_plugins() -> Vec<Plugin> {
    discover_plugins()
        .into_iter()
        .filter(|p| p.is_mcp_server)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_plugin_from_path() {
        // Test regular plugin
        let plugin = Plugin::from_path(PathBuf::from("/usr/bin/ctx-symbols"));
        assert!(plugin.is_some());
        let plugin = plugin.unwrap();
        assert_eq!(plugin.name, "symbols");
        assert!(!plugin.is_mcp_server);

        // Test MCP server plugin
        let plugin = Plugin::from_path(PathBuf::from("/usr/bin/ctx-symbols-mcp"));
        assert!(plugin.is_some());
        let plugin = plugin.unwrap();
        assert_eq!(plugin.name, "symbols");
        assert!(plugin.is_mcp_server);

        // Test non-ctx binary
        let plugin = Plugin::from_path(PathBuf::from("/usr/bin/git"));
        assert!(plugin.is_none());
    }
}
