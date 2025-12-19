//! File-based impact analysis using git changes

use super::diff::DiffAnalysis;
use super::repo::GitRepo;
use crate::config::Config;
use crate::symbols::SymbolStore;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Impact analysis result for a file change
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileImpact {
    /// The changed file
    pub file: String,
    /// Symbols defined in this file
    pub symbols: Vec<String>,
    /// Number of callers (direct)
    pub direct_caller_count: usize,
    /// Number of callers (transitive)
    pub transitive_caller_count: usize,
    /// Files that depend on symbols in this file
    pub dependent_files: Vec<String>,
    /// Impact score (0.0 - 1.0)
    pub impact_score: f32,
}

/// Complete impact analysis for a set of file changes
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileImpactAnalysis {
    /// The file or range analyzed
    pub source: String,
    /// Impact per changed file
    pub file_impacts: Vec<FileImpact>,
    /// Total number of files affected
    pub total_affected_files: usize,
    /// Overall impact score
    pub overall_impact_score: f32,
    /// Risk level assessment
    pub risk_level: RiskLevel,
    /// Recommendations based on impact
    pub recommendations: Vec<String>,
}

/// Risk level for changes
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    Low,
    Medium,
    High,
    Critical,
}

impl RiskLevel {
    pub fn from_score(score: f32) -> Self {
        if score < 0.2 {
            RiskLevel::Low
        } else if score < 0.5 {
            RiskLevel::Medium
        } else if score < 0.8 {
            RiskLevel::High
        } else {
            RiskLevel::Critical
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            RiskLevel::Low => "low",
            RiskLevel::Medium => "medium",
            RiskLevel::High => "high",
            RiskLevel::Critical => "critical",
        }
    }
}

impl std::fmt::Display for RiskLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// Analyze impact of changes to a single file
pub async fn analyze_file_impact(
    config: &Config,
    index_name: &str,
    file_path: &str,
) -> Result<FileImpact> {
    let store = SymbolStore::new(config.clone(), index_name).await?;

    // Find all symbols defined in this file
    let symbols = store.find_by_file(file_path, None).await?;
    let symbol_names: Vec<String> = symbols.iter().map(|s| s.qualified_name.clone()).collect();

    // Find callers for each symbol
    let mut all_callers = HashSet::new();
    let mut transitive_callers = HashSet::new();
    let mut dependent_files = HashSet::new();

    for symbol in &symbols {
        // Get direct callers
        let callers = store.get_callers(&symbol.name, 1).await?;
        for child in &callers.children {
            all_callers.insert(child.name.clone());
            if !child.file_path.is_empty() {
                dependent_files.insert(child.file_path.clone());
            }
        }

        // Get transitive callers (depth 3)
        let deep_callers = store.get_callers(&symbol.name, 3).await?;
        fn collect_callers(
            node: &crate::symbols::CallGraphNode,
            callers: &mut HashSet<String>,
            files: &mut HashSet<String>,
        ) {
            for child in &node.children {
                callers.insert(child.name.clone());
                if !child.file_path.is_empty() {
                    files.insert(child.file_path.clone());
                }
                collect_callers(child, callers, files);
            }
        }
        collect_callers(&deep_callers, &mut transitive_callers, &mut dependent_files);
    }

    // Remove self from dependent files
    dependent_files.remove(file_path);

    // Calculate impact score
    let impact_score = calculate_impact_score(
        all_callers.len(),
        transitive_callers.len(),
        dependent_files.len(),
    );

    Ok(FileImpact {
        file: file_path.to_string(),
        symbols: symbol_names,
        direct_caller_count: all_callers.len(),
        transitive_caller_count: transitive_callers.len() - all_callers.len(),
        dependent_files: dependent_files.into_iter().collect(),
        impact_score,
    })
}

/// Analyze impact of a diff (multiple file changes)
pub async fn analyze_diff_impact(
    config: &Config,
    index_name: &str,
    diff: &DiffAnalysis,
) -> Result<FileImpactAnalysis> {
    let mut file_impacts = Vec::new();
    let mut all_affected_files = HashSet::new();
    let mut total_score = 0.0f32;

    for changed_file in &diff.changed_files {
        match analyze_file_impact(config, index_name, &changed_file.path).await {
            Ok(impact) => {
                all_affected_files.insert(changed_file.path.clone());
                for dep in &impact.dependent_files {
                    all_affected_files.insert(dep.clone());
                }
                total_score += impact.impact_score;
                file_impacts.push(impact);
            }
            Err(e) => {
                tracing::debug!("Could not analyze impact for {}: {}", changed_file.path, e);
            }
        }
    }

    let file_count = file_impacts.len().max(1) as f32;
    let overall_score = (total_score / file_count).min(1.0);
    let risk_level = RiskLevel::from_score(overall_score);

    // Generate recommendations
    let recommendations = generate_recommendations(&file_impacts, risk_level);

    Ok(FileImpactAnalysis {
        source: format!("{}..{}", diff.base_ref, diff.head_ref),
        file_impacts,
        total_affected_files: all_affected_files.len(),
        overall_impact_score: overall_score,
        risk_level,
        recommendations,
    })
}

/// Calculate impact score based on caller counts
fn calculate_impact_score(direct: usize, transitive: usize, files: usize) -> f32 {
    // Weight factors
    let direct_weight = 0.4;
    let transitive_weight = 0.3;
    let files_weight = 0.3;

    // Normalize counts (assume max of 100 for each)
    let direct_norm = (direct as f32 / 100.0).min(1.0);
    let transitive_norm = (transitive as f32 / 200.0).min(1.0);
    let files_norm = (files as f32 / 50.0).min(1.0);

    direct_weight * direct_norm + transitive_weight * transitive_norm + files_weight * files_norm
}

/// Generate recommendations based on impact analysis
fn generate_recommendations(impacts: &[FileImpact], risk_level: RiskLevel) -> Vec<String> {
    let mut recommendations = Vec::new();

    match risk_level {
        RiskLevel::Critical => {
            recommendations.push("⚠️ This change affects many parts of the codebase. Consider splitting into smaller PRs.".to_string());
            recommendations.push("🔍 Review all dependent files for breaking changes.".to_string());
            recommendations
                .push("✅ Ensure comprehensive test coverage before merging.".to_string());
        }
        RiskLevel::High => {
            recommendations
                .push("🔍 Review callers of modified symbols for compatibility.".to_string());
            recommendations.push("✅ Run full test suite before merging.".to_string());
        }
        RiskLevel::Medium => {
            recommendations.push("✅ Run tests for affected modules.".to_string());
        }
        RiskLevel::Low => {
            recommendations.push("✅ Standard review process recommended.".to_string());
        }
    }

    // Add file-specific recommendations
    let high_impact_files: Vec<_> = impacts.iter().filter(|i| i.impact_score > 0.5).collect();

    if !high_impact_files.is_empty() {
        recommendations.push(format!(
            "📄 High-impact files to review carefully: {}",
            high_impact_files
                .iter()
                .map(|i| i.file.clone())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }

    recommendations
}

impl GitRepo {
    /// Analyze impact of changes to a file using the symbol index
    pub async fn change_impact(
        &self,
        config: &Config,
        index_name: &str,
        file_path: &str,
    ) -> Result<FileImpact> {
        analyze_file_impact(config, index_name, file_path).await
    }

    /// Analyze impact of a git range using the symbol index
    pub async fn range_impact(
        &self,
        config: &Config,
        index_name: &str,
        base_ref: &str,
        head_ref: &str,
    ) -> Result<FileImpactAnalysis> {
        let diff = self.diff_analyze(base_ref, head_ref)?;
        analyze_diff_impact(config, index_name, &diff).await
    }
}
