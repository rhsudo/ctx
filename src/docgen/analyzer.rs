//! Codebase structure analyzer for documentation planning
//!
//! Analyzes indexed codebases to extract:
//! - Module hierarchy and dependencies
//! - Public items (functions, structs, traits)
//! - Entry points and main functionality
//! - Documentation coverage

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;

use crate::search::SearchEngine;

/// Information about a module in the codebase
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleInfo {
    pub name: String,
    pub path: String,
    pub doc_comment: Option<String>,
    pub public_items: Vec<PublicItem>,
    pub submodules: Vec<String>,
}

/// A public item (function, struct, trait, etc.)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicItem {
    pub name: String,
    pub kind: ItemKind,
    pub signature: Option<String>,
    pub doc_comment: Option<String>,
    pub file_path: String,
    pub line_number: u32,
}

/// The kind of public item
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ItemKind {
    Function,
    Struct,
    Enum,
    Trait,
    Const,
    Type,
    Macro,
    Module,
}

/// High-level structure of the analyzed codebase
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodebaseStructure {
    pub name: String,
    pub description: Option<String>,
    pub modules: Vec<ModuleInfo>,
    pub entry_points: Vec<String>,
    pub dependencies: Vec<String>,
    pub total_files: usize,
    pub total_public_items: usize,
}

/// Analyzer for extracting codebase structure from an index
pub struct CodebaseAnalyzer {
    search_engine: Arc<SearchEngine>,
}

impl CodebaseAnalyzer {
    pub fn new(search_engine: Arc<SearchEngine>) -> Self {
        Self { search_engine }
    }

    /// Analyze the indexed codebase and return its structure
    pub async fn analyze(&self, index_name: &str) -> Result<CodebaseStructure> {
        let mut modules = Vec::new();
        let mut entry_points = Vec::new();
        let mut seen_modules: HashSet<String> = HashSet::new();

        let mod_results = self
            .search_engine
            .search(index_name, "mod.rs module declaration pub mod", 50)
            .await
            .context("Failed to search for modules")?;

        for result in &mod_results {
            let module_name = extract_module_name(&result.file_path);
            if seen_modules.contains(&module_name) {
                continue;
            }
            seen_modules.insert(module_name.clone());

            let doc_comment = extract_doc_comment(&result.content);
            let public_items = extract_public_items(&result.content, &result.file_path);
            let submodules = extract_submodules(&result.content);

            modules.push(ModuleInfo {
                name: module_name,
                path: result.file_path.clone(),
                doc_comment,
                public_items,
                submodules,
            });
        }

        let main_results = self
            .search_engine
            .search(index_name, "fn main() entry point async fn main", 10)
            .await
            .context("Failed to search for entry points")?;

        for result in &main_results {
            if result.content.contains("fn main")
                || result.content.contains("async fn main")
                || result.file_path.ends_with("main.rs")
            {
                if !entry_points.contains(&result.file_path) {
                    entry_points.push(result.file_path.clone());
                }
            }
        }

        let lib_results = self
            .search_engine
            .search(index_name, "pub use pub mod crate export", 30)
            .await
            .context("Failed to search for public exports")?;

        let mut public_exports: Vec<PublicItem> = Vec::new();
        for result in &lib_results {
            let items = extract_public_items(&result.content, &result.file_path);
            for item in items {
                if !public_exports.iter().any(|e| e.name == item.name) {
                    public_exports.push(item);
                }
            }
        }

        let description = self.extract_project_description(index_name).await.ok();

        let total_public_items: usize = modules.iter().map(|m| m.public_items.len()).sum();

        Ok(CodebaseStructure {
            name: index_name.to_string(),
            description,
            modules,
            entry_points,
            dependencies: Vec::new(),
            total_files: seen_modules.len(),
            total_public_items,
        })
    }

    /// Extract project description from README or lib.rs
    async fn extract_project_description(&self, index_name: &str) -> Result<String> {
        let results = self
            .search_engine
            .search(index_name, "README project description overview", 5)
            .await?;

        for result in results {
            if result.file_path.to_lowercase().contains("readme") {
                let lines: Vec<&str> = result.content.lines().take(10).collect();
                let description = lines.join("\n");
                if !description.is_empty() {
                    return Ok(description);
                }
            }
        }

        let lib_results = self
            .search_engine
            .search(index_name, "//! crate level documentation lib.rs", 5)
            .await?;

        for result in lib_results {
            if result.file_path.ends_with("lib.rs") {
                if let Some(doc) = extract_doc_comment(&result.content) {
                    return Ok(doc);
                }
            }
        }

        Ok(String::new())
    }

    /// Get a summary suitable for the documentation planning prompt
    pub fn summarize_structure(structure: &CodebaseStructure) -> String {
        let mut summary = String::new();

        summary.push_str(&format!("# Codebase: {}\n\n", structure.name));

        if let Some(ref desc) = structure.description {
            summary.push_str(&format!("## Description\n{}\n\n", desc));
        }

        summary.push_str(&format!(
            "## Statistics\n- Modules: {}\n- Public Items: {}\n- Entry Points: {}\n\n",
            structure.modules.len(),
            structure.total_public_items,
            structure.entry_points.len()
        ));

        summary.push_str("## Modules\n");
        for module in &structure.modules {
            summary.push_str(&format!("- **{}** (`{}`)\n", module.name, module.path));
            if let Some(ref doc) = module.doc_comment {
                let first_line = doc.lines().next().unwrap_or("");
                summary.push_str(&format!("  {}\n", first_line));
            }
            if !module.public_items.is_empty() {
                summary.push_str(&format!(
                    "  Public items: {}\n",
                    module
                        .public_items
                        .iter()
                        .map(|i| i.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }

        if !structure.entry_points.is_empty() {
            summary.push_str("\n## Entry Points\n");
            for entry in &structure.entry_points {
                summary.push_str(&format!("- `{}`\n", entry));
            }
        }

        summary
    }
}

/// Extract module name from file path
fn extract_module_name(path: &str) -> String {
    let path = path.trim_start_matches("./").trim_start_matches('/');

    if path.ends_with("mod.rs") {
        let parent = std::path::Path::new(path)
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("unknown");
        return parent.to_string();
    }

    if path.ends_with("lib.rs") {
        return "lib".to_string();
    }

    if path.ends_with("main.rs") {
        return "main".to_string();
    }

    std::path::Path::new(path)
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown")
        .to_string()
}

/// Extract doc comment from content (//! or /// style)
fn extract_doc_comment(content: &str) -> Option<String> {
    let mut doc_lines = Vec::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("//!") {
            doc_lines.push(trimmed.trim_start_matches("//!").trim());
        } else if trimmed.starts_with("///") {
            doc_lines.push(trimmed.trim_start_matches("///").trim());
        } else if !trimmed.is_empty() && !doc_lines.is_empty() {
            break;
        }
    }

    if doc_lines.is_empty() {
        None
    } else {
        Some(doc_lines.join("\n"))
    }
}

/// Extract public items from content
fn extract_public_items(content: &str, file_path: &str) -> Vec<PublicItem> {
    let mut items = Vec::new();
    let lines: Vec<&str> = content.lines().collect();

    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim();

        if !trimmed.starts_with("pub ") {
            continue;
        }

        let (kind, name) = if trimmed.contains("pub fn ") || trimmed.contains("pub async fn ") {
            let name = extract_identifier(trimmed, "fn ");
            (ItemKind::Function, name)
        } else if trimmed.contains("pub struct ") {
            let name = extract_identifier(trimmed, "struct ");
            (ItemKind::Struct, name)
        } else if trimmed.contains("pub enum ") {
            let name = extract_identifier(trimmed, "enum ");
            (ItemKind::Enum, name)
        } else if trimmed.contains("pub trait ") {
            let name = extract_identifier(trimmed, "trait ");
            (ItemKind::Trait, name)
        } else if trimmed.contains("pub const ") {
            let name = extract_identifier(trimmed, "const ");
            (ItemKind::Const, name)
        } else if trimmed.contains("pub type ") {
            let name = extract_identifier(trimmed, "type ");
            (ItemKind::Type, name)
        } else if trimmed.contains("pub mod ") {
            let name = extract_identifier(trimmed, "mod ");
            (ItemKind::Module, name)
        } else {
            continue;
        };

        if let Some(name) = name {
            let doc_comment = if i > 0 {
                let mut doc_lines = Vec::new();
                for j in (0..i).rev() {
                    let prev = lines[j].trim();
                    if prev.starts_with("///") {
                        doc_lines.insert(0, prev.trim_start_matches("///").trim());
                    } else if !prev.is_empty() {
                        break;
                    }
                }
                if doc_lines.is_empty() {
                    None
                } else {
                    Some(doc_lines.join("\n"))
                }
            } else {
                None
            };

            items.push(PublicItem {
                name,
                kind,
                signature: Some(trimmed.to_string()),
                doc_comment,
                file_path: file_path.to_string(),
                line_number: (i + 1) as u32,
            });
        }
    }

    items
}

/// Extract identifier name after a keyword
fn extract_identifier(line: &str, keyword: &str) -> Option<String> {
    let idx = line.find(keyword)?;
    let after = &line[idx + keyword.len()..];
    let name: String = after
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

/// Extract submodule declarations from content
fn extract_submodules(content: &str) -> Vec<String> {
    let mut submodules = Vec::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if (trimmed.starts_with("pub mod ") || trimmed.starts_with("mod "))
            && !trimmed.contains('{')
        {
            let keyword = if trimmed.starts_with("pub mod ") {
                "pub mod "
            } else {
                "mod "
            };
            if let Some(name) = extract_identifier(trimmed, keyword) {
                submodules.push(name);
            }
        }
    }

    submodules
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_module_name() {
        assert_eq!(extract_module_name("src/docgen/mod.rs"), "docgen");
        assert_eq!(extract_module_name("src/lib.rs"), "lib");
        assert_eq!(extract_module_name("src/main.rs"), "main");
        assert_eq!(extract_module_name("src/config.rs"), "config");
    }

    #[test]
    fn test_extract_doc_comment() {
        let content = r#"//! Module documentation
//! Second line

pub fn example() {}"#;
        assert_eq!(
            extract_doc_comment(content),
            Some("Module documentation\nSecond line".to_string())
        );
    }

    #[test]
    fn test_extract_identifier() {
        assert_eq!(
            extract_identifier("pub fn my_function()", "fn "),
            Some("my_function".to_string())
        );
        assert_eq!(
            extract_identifier("pub struct MyStruct {", "struct "),
            Some("MyStruct".to_string())
        );
    }

    #[test]
    fn test_extract_submodules() {
        let content = r#"pub mod analyzer;
mod internal;
pub mod engine;"#;
        let subs = extract_submodules(content);
        assert_eq!(subs, vec!["analyzer", "internal", "engine"]);
    }
}
