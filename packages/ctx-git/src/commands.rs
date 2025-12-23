//! High-level commands for git operations
//!
//! This module provides the command implementations for the ctx-git CLI
//! and MCP server.

use anyhow::Result;
use ctx_core::config::Config;
use crate::{
    analyze_diff_impact, analyze_file_impact, BlameEntry, BlameInfo, DiffAnalysis,
    FileImpact, FileImpactAnalysis, GitRepo,
};
use ctx_symbols::{CallGraphNode, SymbolStore};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Analyze a git diff range and find affected code
pub async fn analyze_diff(range: &str, index_name: &str) -> Result<DiffWithImpact> {
    // Parse range (e.g., "HEAD~5..HEAD", "main..feature")
    let (base_ref, head_ref) = parse_range(range)?;

    let cwd = std::env::current_dir()?;
    let repo = GitRepo::open(&cwd)?;
    let diff = repo.diff_analyze(&base_ref, &head_ref)?;

    // Analyze impact if we have an index
    let config = Config::load(None)?;
    let impact = analyze_diff_impact(&config, index_name, &diff).await.ok();

    Ok(DiffWithImpact { diff, impact })
}

/// Analyze a git diff without impact analysis
pub fn analyze_diff_files_only(range: &str) -> Result<DiffAnalysis> {
    let (base_ref, head_ref) = parse_range(range)?;

    let cwd = std::env::current_dir()?;
    let repo = GitRepo::open(&cwd)?;
    repo.diff_analyze(&base_ref, &head_ref)
}

/// Diff analysis result with optional impact information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffWithImpact {
    pub diff: DiffAnalysis,
    pub impact: Option<FileImpactAnalysis>,
}

/// Search git blame for commits matching a query
pub fn search_blame(
    query: &str,
    files: Option<Vec<String>>,
    limit: usize,
) -> Result<Vec<BlameSearchResult>> {
    let cwd = std::env::current_dir()?;
    let repo = GitRepo::open(&cwd)?;

    // Get list of files to search
    let search_files = match files {
        Some(f) => f,
        None => repo.tracked_files()?,
    };

    let query_lower = query.to_lowercase();
    let mut results = Vec::new();

    for file in search_files {
        if results.len() >= limit {
            break;
        }

        // Skip binary files and very large files
        let path = Path::new(&file);
        if let Some(ext) = path.extension() {
            let ext_str = ext.to_string_lossy().to_lowercase();
            if matches!(
                ext_str.as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "ico" | "woff" | "woff2" | "ttf" | "eot"
            ) {
                continue;
            }
        }

        match repo.blame_file(&file) {
            Ok(blame) => {
                for entry in &blame.entries {
                    // Match against author, message, or SHA
                    let matches = entry.author.to_lowercase().contains(&query_lower)
                        || entry.message.to_lowercase().contains(&query_lower)
                        || entry.short_sha.contains(&query_lower)
                        || entry.commit_sha.contains(&query_lower);

                    if matches {
                        results.push(BlameSearchResult {
                            file: file.clone(),
                            entry: entry.clone(),
                        });

                        if results.len() >= limit {
                            break;
                        }
                    }
                }
            }
            Err(e) => {
                tracing::debug!("Could not blame file {}: {}", file, e);
            }
        }
    }

    Ok(results)
}

/// Result from blame search
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlameSearchResult {
    pub file: String,
    pub entry: BlameEntry,
}

/// Analyze the impact of changes to a file
pub async fn analyze_change_impact(
    file: &str,
    index_name: &str,
    transitive: bool,
) -> Result<ChangeImpactResult> {
    let config = Config::load(None)?;
    let file_impact = analyze_file_impact(&config, index_name, file).await?;

    // If transitive analysis is requested, get the full impact
    let transitive_impact = if transitive {
        // Get callers at depth 3 for transitive analysis
        let store = SymbolStore::new(config.clone(), index_name).await?;
        let mut transitive_callers = Vec::new();

        for symbol_name in &file_impact.symbols {
            if let Ok(callers) = store.get_callers(symbol_name, 3).await {
                collect_all_callers(&callers, &mut transitive_callers);
            }
        }

        Some(transitive_callers)
    } else {
        None
    };

    Ok(ChangeImpactResult {
        file_impact,
        transitive_callers: transitive_impact,
    })
}

/// Result of change impact analysis
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeImpactResult {
    pub file_impact: FileImpact,
    pub transitive_callers: Option<Vec<CallerInfo>>,
}

/// Information about a caller
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallerInfo {
    pub name: String,
    pub file_path: String,
    pub line: u32,
    pub depth: u32,
}

/// Recursively collect all callers from a call graph
fn collect_all_callers(node: &CallGraphNode, callers: &mut Vec<CallerInfo>) {
    for child in &node.children {
        callers.push(CallerInfo {
            name: child.name.clone(),
            file_path: child.file_path.clone(),
            line: child.line,
            depth: 1, // Will be updated based on recursion
        });
        collect_all_callers_recursive(child, callers, 2);
    }
}

fn collect_all_callers_recursive(
    node: &CallGraphNode,
    callers: &mut Vec<CallerInfo>,
    depth: u32,
) {
    for child in &node.children {
        callers.push(CallerInfo {
            name: child.name.clone(),
            file_path: child.file_path.clone(),
            line: child.line,
            depth,
        });
        collect_all_callers_recursive(child, callers, depth + 1);
    }
}

/// Get blame information for a file
pub fn get_blame(file: &str) -> Result<BlameInfo> {
    let cwd = std::env::current_dir()?;
    let repo = GitRepo::open(&cwd)?;
    repo.blame_file(file)
}

/// Parse a git range string into base and head refs
fn parse_range(range: &str) -> Result<(String, String)> {
    if let Some((base, head)) = range.split_once("..") {
        Ok((base.to_string(), head.to_string()))
    } else {
        // Assume it's a single ref, compare against HEAD
        Ok((range.to_string(), "HEAD".to_string()))
    }
}
