//! Probe binary management - extraction and caching of embedded probe binary
//!
//! This module handles extracting the embedded probe binary to a cache directory
//! and provides utilities for executing probe commands.

use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::OnceLock;

/// Embedded probe binary (included at compile time if available)
#[cfg(feature = "probe_embedded")]
static PROBE_BINARY: &[u8] = include_bytes!(env!("PROBE_BINARY_PATH"));

/// Cached path to the extracted probe binary
static PROBE_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Get the path to the probe binary, extracting it if necessary
///
/// Returns None if probe is not available (not embedded and not in PATH)
pub fn get_probe_path() -> Option<&'static PathBuf> {
    PROBE_PATH
        .get_or_init(|| {
            // First try embedded binary
            #[cfg(feature = "probe_embedded")]
            {
                match extract_embedded_probe() {
                    Ok(path) => {
                        tracing::info!("Using embedded probe binary at {}", path.display());
                        return Some(path);
                    }
                    Err(e) => {
                        tracing::warn!("Failed to extract embedded probe: {}", e);
                    }
                }
            }

            // Fallback to probe in PATH
            if let Ok(output) = std::process::Command::new("which").arg("probe").output() {
                if output.status.success() {
                    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    if !path.is_empty() {
                        tracing::info!("Using probe from PATH: {}", path);
                        return Some(PathBuf::from(path));
                    }
                }
            }

            tracing::warn!("Probe binary not available - hybrid search will be disabled");
            None
        })
        .as_ref()
}

/// Check if probe is available
pub fn is_probe_available() -> bool {
    get_probe_path().is_some()
}

/// Extract the embedded probe binary to the cache directory
#[cfg(feature = "probe_embedded")]
fn extract_embedded_probe() -> Result<PathBuf> {
    use sha2::{Digest, Sha256};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    // Calculate hash of embedded binary for cache invalidation
    let mut hasher = Sha256::new();
    hasher.update(PROBE_BINARY);
    let hash = format!("{:x}", hasher.finalize());
    let short_hash = &hash[..12];

    // Determine cache directory
    let cache_dir = get_cache_dir()?;
    let probe_dir = cache_dir.join("probe");
    fs::create_dir_all(&probe_dir).context("Failed to create probe cache directory")?;

    // Binary path includes hash for automatic updates
    let binary_name = format!("probe-{}", short_hash);
    let binary_path = probe_dir.join(&binary_name);

    // Check if already extracted with correct hash
    if binary_path.exists() {
        tracing::debug!("Using cached probe binary: {}", binary_path.display());
        return Ok(binary_path);
    }

    // Clean up old versions
    if let Ok(entries) = fs::read_dir(&probe_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with("probe-") && name != binary_name.as_str() {
                let _ = fs::remove_file(entry.path());
                tracing::debug!("Removed old probe binary: {}", entry.path().display());
            }
        }
    }

    // Extract binary
    tracing::info!("Extracting probe binary to {}", binary_path.display());
    fs::write(&binary_path, PROBE_BINARY).context("Failed to write probe binary")?;

    // Make executable (Unix)
    #[cfg(unix)]
    {
        let mut perms = fs::metadata(&binary_path)?.permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&binary_path, perms)?;
    }

    // Verify it works
    let output = std::process::Command::new(&binary_path)
        .arg("--version")
        .output()
        .context("Failed to execute extracted probe binary")?;

    if !output.status.success() {
        anyhow::bail!(
            "Extracted probe binary failed verification: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let version = String::from_utf8_lossy(&output.stdout);
    tracing::info!("Probe binary ready: {}", version.trim());

    Ok(binary_path)
}

/// Get the cache directory for indexer
fn get_cache_dir() -> Result<PathBuf> {
    // Try XDG cache dir first
    if let Ok(xdg_cache) = std::env::var("XDG_CACHE_HOME") {
        return Ok(PathBuf::from(xdg_cache).join("indexer"));
    }

    // Fall back to ~/.cache/indexer
    let home = std::env::var("HOME").context("HOME environment variable not set")?;
    Ok(PathBuf::from(home).join(".cache").join("indexer"))
}

/// Get the version of the probe binary
pub fn get_probe_version() -> Option<String> {
    let probe_path = get_probe_path()?;

    let output = std::process::Command::new(probe_path)
        .arg("--version")
        .output()
        .ok()?;

    if output.status.success() {
        Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cache_dir() {
        let cache_dir = get_cache_dir();
        assert!(cache_dir.is_ok());
        let dir = cache_dir.unwrap();
        assert!(dir.to_string_lossy().contains("indexer"));
    }

    #[test]
    fn test_probe_availability_check() {
        // This test just ensures the check doesn't panic
        let _ = is_probe_available();
    }
}
