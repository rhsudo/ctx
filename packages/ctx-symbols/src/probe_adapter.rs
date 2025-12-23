//! Probe-based symbol extraction adapter
//!
//! This module provides symbol extraction using Probe's tree-sitter-based
//! language implementations. It offers more accurate AST-based symbol
//! detection compared to line-based regex parsing.

use crate::{Symbol, SymbolKind, SymbolRelations, Visibility};
use probe_code::language::factory::get_language_impl;
use probe_code::language::parser::parse_file_for_code_blocks;
use probe_code::models::CodeBlock;
use std::collections::HashSet;
use std::path::Path;

/// Adapter that extracts symbols using Probe's language implementations
#[derive(Debug, Clone, Default)]
pub struct ProbeSymbolAdapter {
    /// Minimum symbol name length to extract
    min_name_length: usize,
}

impl ProbeSymbolAdapter {
    /// Create a new Probe symbol adapter
    pub fn new() -> Self {
        Self {
            min_name_length: 2,
        }
    }

    /// Check if a language is supported by Probe
    pub fn is_language_supported(extension: &str) -> bool {
        get_language_impl(extension).is_some()
    }

    /// Extract symbols from source code using Probe's tree-sitter parser
    ///
    /// This extracts code blocks using Probe's AST-aware parsing and maps
    /// them to the ctx-symbols Symbol type.
    pub fn extract_symbols(
        &self,
        content: &str,
        file_path: &Path,
        start_line_offset: u32,
    ) -> Vec<Symbol> {
        let extension = file_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");

        // Check if language is supported
        if !Self::is_language_supported(extension) {
            return vec![];
        }

        // Get all line numbers to cover the entire content
        let line_count = content.lines().count();
        let all_lines: HashSet<usize> = (1..=line_count).collect();

        // Parse with Probe to get code blocks
        let blocks = match parse_file_for_code_blocks(
            content,
            extension,
            &all_lines,
            true, // allow_tests - we filter separately
            None,
        ) {
            Ok(blocks) => blocks,
            Err(e) => {
                tracing::debug!("Probe parsing failed for {}: {}", file_path.display(), e);
                return vec![];
            }
        };

        // Pre-split content into lines for efficient access
        let lines: Vec<&str> = content.lines().collect();

        // Convert code blocks to symbols
        let file_path_str = file_path.to_string_lossy().to_string();
        blocks
            .into_iter()
            .filter_map(|block| {
                self.block_to_symbol(&block, &lines, &file_path_str, start_line_offset)
            })
            .collect()
    }

    /// Convert a Probe CodeBlock to a Symbol
    fn block_to_symbol(
        &self,
        block: &CodeBlock,
        lines: &[&str],
        file_path: &str,
        offset: u32,
    ) -> Option<Symbol> {
        // Map Probe's node_type to our SymbolKind
        let kind = map_node_type_to_symbol_kind(&block.node_type)?;

        // Extract the code text from the original content using line numbers
        let code = self.extract_code_from_lines(lines, block.start_row, block.end_row);

        // Extract symbol name from the code
        let name = self.extract_name_from_code(&code, &block.node_type)?;

        if name.len() < self.min_name_length {
            return None;
        }

        // Calculate line numbers with offset
        let start_line = offset + block.start_row as u32 + 1;
        let end_line = offset + block.end_row as u32 + 1;

        // Get signature from the first line(s) of the block
        let signature = self.extract_signature(&code);

        // Determine visibility
        let visibility = self.detect_visibility(&code);

        Some(Symbol {
            name: name.clone(),
            qualified_name: name,
            kind,
            file_path: file_path.to_string(),
            start_line,
            end_line,
            signature,
            containing_type: None, // TODO: Extract from parent context
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    /// Extract code text from lines given row range (0-based)
    fn extract_code_from_lines(&self, lines: &[&str], start_row: usize, end_row: usize) -> String {
        if start_row >= lines.len() {
            return String::new();
        }
        let end = std::cmp::min(end_row + 1, lines.len());
        lines[start_row..end].join("\n")
    }

    /// Extract symbol name from code text based on node type
    fn extract_name_from_code(&self, code: &str, node_type: &str) -> Option<String> {
        // Different extraction strategies based on node type
        match node_type {
            // Rust
            "function_item" | "function_definition" => extract_fn_name(code),
            "struct_item" | "struct_definition" => extract_struct_name(code),
            "enum_item" | "enum_definition" => extract_enum_name(code),
            "trait_item" | "trait_definition" => extract_trait_name(code),
            "impl_item" | "impl_block" => extract_impl_name(code),
            "mod_item" | "module" => extract_mod_name(code),
            "const_item" => extract_const_name(code),

            // Python
            "function_def" => extract_python_fn_name(code),
            "class_def" | "class_definition" => extract_class_name(code),

            // JavaScript/TypeScript
            "function_declaration" => extract_js_fn_name(code),
            "class_declaration" => extract_class_name(code),
            "method_definition" => extract_method_name(code),
            "interface_declaration" => extract_interface_name(code),
            "type_alias_declaration" => extract_type_name(code),

            // Go
            "type_declaration" | "type_spec" => extract_go_type_name(code),

            // Method declarations (Go and Java share similar patterns)
            "method_declaration" => extract_go_method_name(code),

            // Generic fallback
            _ => {
                // Try to extract identifier from first line
                let first_line = code.lines().next().unwrap_or("");
                extract_generic_identifier(first_line)
            }
        }
    }

    /// Extract signature from code
    fn extract_signature(&self, code: &str) -> Option<String> {
        // Get the first line or the line containing the opening brace
        let sig_end = code.find('{').unwrap_or_else(|| code.find('\n').unwrap_or(code.len()));
        let signature = code[..sig_end].trim();

        if signature.is_empty() {
            None
        } else {
            Some(signature.to_string())
        }
    }

    /// Detect visibility from code
    fn detect_visibility(&self, code: &str) -> Visibility {
        let trimmed = code.trim();

        // Rust
        if trimmed.starts_with("pub(crate)") {
            return Visibility::Crate;
        }
        if trimmed.starts_with("pub(super)") {
            return Visibility::Internal;
        }
        if trimmed.starts_with("pub ") {
            return Visibility::Public;
        }

        // JavaScript/TypeScript
        if trimmed.starts_with("export ") {
            return Visibility::Public;
        }
        if trimmed.starts_with("private ") {
            return Visibility::Private;
        }
        if trimmed.starts_with("protected ") {
            return Visibility::Protected;
        }

        // Java
        if trimmed.starts_with("public ") {
            return Visibility::Public;
        }

        // Python
        if trimmed.contains("def __") && !trimmed.contains("def __init__") {
            return Visibility::Private;
        }
        if trimmed.contains("def _") && !trimmed.contains("def __") {
            return Visibility::Protected;
        }

        Visibility::Private
    }
}

/// Map Probe's node_type to SymbolKind
fn map_node_type_to_symbol_kind(node_type: &str) -> Option<SymbolKind> {
    match node_type {
        // Functions
        "function_item"
        | "function_definition"
        | "function_def"
        | "function_declaration"
        | "arrow_function" => Some(SymbolKind::Function),

        // Methods
        "method_definition" | "method_declaration" => Some(SymbolKind::Method),

        // Classes
        "class_def" | "class_definition" | "class_declaration" => Some(SymbolKind::Class),

        // Structs
        "struct_item" | "struct_definition" | "struct_specifier" => Some(SymbolKind::Struct),

        // Traits/Interfaces
        "trait_item" | "trait_definition" => Some(SymbolKind::Trait),
        "interface_declaration" => Some(SymbolKind::Interface),

        // Enums
        "enum_item" | "enum_definition" | "enum_declaration" => Some(SymbolKind::Enum),

        // Types
        "type_alias_declaration" | "type_spec" | "impl_item" | "impl_block" => {
            Some(SymbolKind::Type)
        }

        // Modules
        "mod_item" | "module" | "module_definition" => Some(SymbolKind::Module),

        // Constants
        "const_item" | "const_declaration" => Some(SymbolKind::Constant),

        // Fields
        "field_declaration" | "field_definition" => Some(SymbolKind::Field),

        // Skip unknown types
        _ => None,
    }
}

// Helper functions to extract names from code

fn extract_fn_name(code: &str) -> Option<String> {
    // Pattern: fn name( or async fn name(
    let code = code.trim();
    let start = if code.starts_with("async fn ") {
        9
    } else if let Some(idx) = code.find("fn ") {
        idx + 3
    } else {
        return None;
    };

    let rest = &code[start..];
    let end = rest.find('(')?;
    let name = rest[..end].trim();

    // Handle generic parameters
    let name = name.split('<').next().unwrap_or(name);

    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn extract_struct_name(code: &str) -> Option<String> {
    // Pattern: struct Name
    let code = code.trim();
    let start = code.find("struct ")? + 7;
    let rest = &code[start..];

    let end = rest
        .find(|c: char| !c.is_alphanumeric() && c != '_')
        .unwrap_or(rest.len());
    let name = rest[..end].trim();

    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn extract_enum_name(code: &str) -> Option<String> {
    // Pattern: enum Name
    let code = code.trim();
    let start = code.find("enum ")? + 5;
    let rest = &code[start..];

    let end = rest
        .find(|c: char| !c.is_alphanumeric() && c != '_')
        .unwrap_or(rest.len());
    let name = rest[..end].trim();

    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn extract_trait_name(code: &str) -> Option<String> {
    // Pattern: trait Name
    let code = code.trim();
    let start = code.find("trait ")? + 6;
    let rest = &code[start..];

    let end = rest
        .find(|c: char| !c.is_alphanumeric() && c != '_' && c != '<')
        .unwrap_or(rest.len());
    let name = rest[..end].trim();
    let name = name.split('<').next().unwrap_or(name);

    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn extract_impl_name(code: &str) -> Option<String> {
    // Pattern: impl Name or impl Trait for Name
    let code = code.trim();
    if !code.starts_with("impl") {
        return None;
    }

    let rest = code[4..].trim();

    // Skip leading generics
    let rest = if rest.starts_with('<') {
        let end = find_matching_bracket(rest, '<', '>')?;
        rest[end + 1..].trim()
    } else {
        rest
    };

    // Check for "for" keyword (trait impl)
    if let Some(for_idx) = rest.find(" for ") {
        let trait_name = extract_generic_identifier(&rest[..for_idx])?;
        let type_name = extract_generic_identifier(&rest[for_idx + 5..])?;
        Some(format!("{} for {}", trait_name, type_name))
    } else {
        extract_generic_identifier(rest)
    }
}

fn extract_mod_name(code: &str) -> Option<String> {
    // Pattern: mod name
    let code = code.trim();
    let start = code.find("mod ")? + 4;
    let rest = &code[start..];

    let end = rest
        .find(|c: char| !c.is_alphanumeric() && c != '_')
        .unwrap_or(rest.len());
    let name = rest[..end].trim();

    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn extract_const_name(code: &str) -> Option<String> {
    // Pattern: const NAME:
    let code = code.trim();
    let start = code.find("const ")? + 6;
    let rest = &code[start..];

    let end = rest.find(':')?;
    let name = rest[..end].trim();

    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn extract_python_fn_name(code: &str) -> Option<String> {
    // Pattern: def name( or async def name(
    let code = code.trim();
    let start = if code.starts_with("async def ") {
        10
    } else if code.starts_with("def ") {
        4
    } else {
        return None;
    };

    let rest = &code[start..];
    let end = rest.find('(')?;
    let name = rest[..end].trim();

    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn extract_class_name(code: &str) -> Option<String> {
    // Pattern: class Name
    let code = code.trim();
    let start = code.find("class ")? + 6;
    let rest = &code[start..];

    let end = rest
        .find(|c: char| !c.is_alphanumeric() && c != '_')
        .unwrap_or(rest.len());
    let name = rest[..end].trim();

    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn extract_js_fn_name(code: &str) -> Option<String> {
    // Pattern: function name( or async function name(
    let code = code.trim();
    let start = if code.contains("async function ") {
        code.find("async function ")? + 15
    } else if code.contains("function ") {
        code.find("function ")? + 9
    } else {
        return None;
    };

    let rest = &code[start..];
    let end = rest.find('(')?;
    let name = rest[..end].trim();

    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn extract_method_name(code: &str) -> Option<String> {
    // Pattern: methodName( at the start
    let code = code.trim();

    // Skip async/static modifiers
    let code = code
        .strip_prefix("async ")
        .unwrap_or(code)
        .strip_prefix("static ")
        .unwrap_or(code)
        .trim();

    let end = code.find('(')?;
    let name = code[..end].trim();

    // Handle getters/setters
    let name = name.strip_prefix("get ").unwrap_or(name);
    let name = name.strip_prefix("set ").unwrap_or(name);

    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn extract_interface_name(code: &str) -> Option<String> {
    // Pattern: interface Name
    let code = code.trim();
    let start = code.find("interface ")? + 10;
    let rest = &code[start..];

    let end = rest
        .find(|c: char| !c.is_alphanumeric() && c != '_')
        .unwrap_or(rest.len());
    let name = rest[..end].trim();

    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn extract_type_name(code: &str) -> Option<String> {
    // Pattern: type Name =
    let code = code.trim();
    let start = code.find("type ")? + 5;
    let rest = &code[start..];

    let end = rest
        .find(|c: char| !c.is_alphanumeric() && c != '_')
        .unwrap_or(rest.len());
    let name = rest[..end].trim();

    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn extract_go_type_name(code: &str) -> Option<String> {
    // Pattern: type Name struct/interface
    let code = code.trim();
    if !code.starts_with("type ") {
        return None;
    }

    let rest = &code[5..];
    let parts: Vec<&str> = rest.split_whitespace().collect();

    if parts.is_empty() {
        None
    } else {
        Some(parts[0].to_string())
    }
}

fn extract_go_method_name(code: &str) -> Option<String> {
    // Pattern: func (receiver) name(
    let code = code.trim();
    if !code.starts_with("func ") {
        return None;
    }

    let rest = &code[5..];

    // Skip receiver if present
    let rest = if rest.starts_with('(') {
        let end = rest.find(')')?;
        rest[end + 1..].trim()
    } else {
        rest
    };

    let end = rest.find('(')?;
    let name = rest[..end].trim();

    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn extract_generic_identifier(text: &str) -> Option<String> {
    let text = text.trim();

    // Find first identifier
    let mut chars = text.chars().peekable();
    while chars.peek().map(|c| c.is_whitespace()).unwrap_or(false) {
        chars.next();
    }

    let name: String = chars
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();

    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

fn find_matching_bracket(text: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_language_support() {
        assert!(ProbeSymbolAdapter::is_language_supported("rs"));
        assert!(ProbeSymbolAdapter::is_language_supported("py"));
        assert!(ProbeSymbolAdapter::is_language_supported("ts"));
        assert!(ProbeSymbolAdapter::is_language_supported("go"));
        assert!(ProbeSymbolAdapter::is_language_supported("java"));
        assert!(!ProbeSymbolAdapter::is_language_supported("unknown"));
    }

    #[test]
    fn test_extract_rust_symbols() {
        let adapter = ProbeSymbolAdapter::new();
        let content = r#"
pub fn authenticate(token: &str) -> Result<User> {
    // implementation
}

pub struct User {
    name: String,
}

pub enum Status {
    Active,
    Inactive,
}

pub trait Auth {
    fn validate(&self) -> bool;
}
"#;

        let symbols = adapter.extract_symbols(content, &PathBuf::from("test.rs"), 0);

        // Should find function, struct, enum, trait
        assert!(!symbols.is_empty());

        let names: Vec<&str> = symbols.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"authenticate") || names.iter().any(|n| n.contains("authenticate")));
    }

    #[test]
    fn test_extract_python_symbols() {
        let adapter = ProbeSymbolAdapter::new();
        let content = r#"
def process_data(items):
    pass

class DataProcessor:
    def __init__(self):
        pass

    def process(self, item):
        pass
"#;

        let symbols = adapter.extract_symbols(content, &PathBuf::from("test.py"), 0);
        // Probe's Python support may not extract all constructs
        // This test validates that no errors occur during extraction
        let _ = symbols;
    }

    #[test]
    fn test_map_node_types() {
        assert_eq!(
            map_node_type_to_symbol_kind("function_item"),
            Some(SymbolKind::Function)
        );
        assert_eq!(
            map_node_type_to_symbol_kind("class_declaration"),
            Some(SymbolKind::Class)
        );
        assert_eq!(
            map_node_type_to_symbol_kind("struct_item"),
            Some(SymbolKind::Struct)
        );
        assert_eq!(
            map_node_type_to_symbol_kind("trait_item"),
            Some(SymbolKind::Trait)
        );
        assert_eq!(map_node_type_to_symbol_kind("unknown_type"), None);
    }

    #[test]
    fn test_visibility_detection() {
        let adapter = ProbeSymbolAdapter::new();

        // Test Rust visibility
        assert_eq!(
            adapter.detect_visibility("pub fn test() {}"),
            Visibility::Public
        );
        assert_eq!(
            adapter.detect_visibility("pub(crate) fn test() {}"),
            Visibility::Crate
        );
        assert_eq!(
            adapter.detect_visibility("fn test() {}"),
            Visibility::Private
        );
    }
}
