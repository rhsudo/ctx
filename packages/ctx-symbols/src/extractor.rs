//! Symbol extraction from source code using tree-sitter
//!
//! This transformer extracts symbol definitions (functions, classes, structs, etc.)
//! and function calls from code chunks during the indexing pipeline.
//! Phase 4 adds type relationship extraction (implements, extends, generics).

use super::call_graph::CallExtractor;
use super::{Symbol, SymbolKind, SymbolRelations, Visibility};
use anyhow::Result;
use std::path::Path;
use swiftide::indexing::Node;
use swiftide::traits::{Transformer, WithIndexingDefaults};

/// Transformer that extracts symbols from code chunks
#[derive(Clone)]
pub struct SymbolExtractor {
    /// Minimum symbol name length to extract
    min_name_length: usize,
    /// Whether to extract function calls (Phase 2)
    extract_calls: bool,
    /// Whether to extract type relationships (Phase 4)
    extract_types: bool,
    /// Call extractor for Phase 2 call graph analysis
    call_extractor: CallExtractor,
}

impl Default for SymbolExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl SymbolExtractor {
    pub fn new() -> Self {
        Self {
            min_name_length: 2,
            extract_calls: true,
            extract_types: true,
            call_extractor: CallExtractor::new(),
        }
    }

    /// Create extractor with custom settings
    pub fn with_settings(extract_calls: bool, extract_types: bool) -> Self {
        Self {
            min_name_length: 2,
            extract_calls,
            extract_types,
            call_extractor: CallExtractor::new(),
        }
    }

    /// Extract symbols from a code chunk based on file extension
    pub fn extract_symbols(
        &self,
        content: &str,
        file_path: &Path,
        start_line_offset: u32,
    ) -> Vec<Symbol> {
        let extension = file_path.extension().and_then(|e| e.to_str()).unwrap_or("");

        match extension {
            "rs" => self.extract_rust_symbols(content, file_path, start_line_offset),
            "py" => self.extract_python_symbols(content, file_path, start_line_offset),
            "ts" | "tsx" | "js" | "jsx" => {
                self.extract_typescript_symbols(content, file_path, start_line_offset)
            }
            "go" => self.extract_go_symbols(content, file_path, start_line_offset),
            "java" => self.extract_java_symbols(content, file_path, start_line_offset),
            _ => vec![],
        }
    }

    fn extract_rust_symbols(&self, content: &str, file_path: &Path, offset: u32) -> Vec<Symbol> {
        let mut symbols = vec![];
        let file_path_str = file_path.to_string_lossy().to_string();
        let lines: Vec<&str> = content.lines().collect();

        for (line_num, line) in lines.iter().enumerate() {
            let line = line.trim();
            let absolute_line = offset + line_num as u32 + 1;

            // Functions: pub fn name(...) or fn name(...)
            // Also handle split signatures where "fn" is at end of previous chunk
            if let Some(symbol) = self.parse_rust_fn(line, &file_path_str, absolute_line) {
                symbols.push(symbol);
            } else if line_num == 0 && !line.is_empty() {
                // Check if this is a continuation of a function signature from previous chunk
                // e.g., chunk starts with "render_pages_to_images(" after "fn" was in previous chunk
                if let Some(symbol) =
                    self.parse_rust_fn_continuation(line, &file_path_str, absolute_line)
                {
                    symbols.push(symbol);
                }
            }

            // Structs: pub struct Name or struct Name
            if let Some(symbol) = self.parse_rust_struct(line, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }

            // Enums: pub enum Name or enum Name
            if let Some(symbol) = self.parse_rust_enum(line, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }

            // Traits: pub trait Name or trait Name
            if let Some(symbol) = self.parse_rust_trait(line, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }

            // Impl blocks: impl Name or impl Trait for Name (Phase 4: type relationships)
            if self.extract_types {
                if let Some(symbol) = self.parse_rust_impl(line, &file_path_str, absolute_line) {
                    symbols.push(symbol);
                }
            }

            // Modules: pub mod name or mod name
            if let Some(symbol) = self.parse_rust_mod(line, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }

            // Constants: pub const NAME or const NAME
            if let Some(symbol) = self.parse_rust_const(line, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }
        }

        symbols
    }

    /// Parse a function continuation where the chunk starts with just the function name
    /// This handles cases where AST chunking splits "fn" from "function_name("
    fn parse_rust_fn_continuation(
        &self,
        line: &str,
        file_path: &str,
        line_num: u32,
    ) -> Option<Symbol> {
        // Line should look like: "function_name(" or " function_name("
        let line = line.trim();

        // Must start with an identifier (letter or underscore) and contain opening paren
        if !line
            .chars()
            .next()
            .map(|c| c.is_ascii_alphabetic() || c == '_')
            .unwrap_or(false)
        {
            return None;
        }

        let name_end = line.find('(')?;
        let name = line[..name_end].trim();

        // Validate it looks like a valid Rust function name
        if name.is_empty() || name.len() < self.min_name_length {
            return None;
        }

        // Must be a valid identifier (alphanumeric + underscore, possibly with generics)
        let name_without_generics = name.split('<').next().unwrap_or(name);
        if !name_without_generics
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return None;
        }

        Some(Symbol {
            name: name.to_string(),
            qualified_name: name.to_string(),
            kind: SymbolKind::Function,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(format!("fn {}", line)),
            containing_type: None,
            visibility: Visibility::Private, // Assume private since we can't see the "pub" from previous chunk
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn parse_rust_fn(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let (visibility, rest) = self.extract_rust_visibility(line);

        // Match: fn name( or async fn name(
        let fn_start = if rest.starts_with("async fn ") {
            Some(9)
        } else if rest.starts_with("fn ") {
            Some(3)
        } else {
            None
        }?;

        let rest = &rest[fn_start..];
        let name_end = rest.find('(')?;
        let name = rest[..name_end].trim();

        if name.len() < self.min_name_length {
            return None;
        }

        // Try to extract full signature
        let signature = self.extract_signature(line);

        Some(Symbol {
            name: name.to_string(),
            qualified_name: name.to_string(),
            kind: SymbolKind::Function,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(signature),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn parse_rust_struct(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let (visibility, rest) = self.extract_rust_visibility(line);

        if !rest.starts_with("struct ") {
            return None;
        }

        let rest = &rest[7..];
        let name = self.extract_identifier(rest)?;

        if name.len() < self.min_name_length {
            return None;
        }

        Some(Symbol {
            name: name.clone(),
            qualified_name: name,
            kind: SymbolKind::Struct,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn parse_rust_enum(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let (visibility, rest) = self.extract_rust_visibility(line);

        if !rest.starts_with("enum ") {
            return None;
        }

        let rest = &rest[5..];
        let name = self.extract_identifier(rest)?;

        if name.len() < self.min_name_length {
            return None;
        }

        Some(Symbol {
            name: name.clone(),
            qualified_name: name,
            kind: SymbolKind::Enum,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn parse_rust_trait(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let (visibility, rest) = self.extract_rust_visibility(line);

        if !rest.starts_with("trait ") {
            return None;
        }

        let rest = &rest[6..];
        let name = self.extract_identifier(rest)?;

        if name.len() < self.min_name_length {
            return None;
        }

        Some(Symbol {
            name: name.clone(),
            qualified_name: name,
            kind: SymbolKind::Trait,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn parse_rust_impl(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        if !line.starts_with("impl") {
            return None;
        }

        let rest = line[4..].trim();

        // impl Trait for Type (trait implementation)
        if let Some(for_idx) = rest.find(" for ") {
            let trait_part = &rest[..for_idx];
            let type_part = &rest[for_idx + 5..];

            // Handle generics in trait name (e.g., impl<T> From<T> for MyType)
            let trait_name = self.extract_type_with_generics(trait_part);
            let type_name = self.extract_type_with_generics(type_part);

            if trait_name.is_empty() || type_name.is_empty() {
                return None;
            }

            // Store the implementation relationship
            let relations = SymbolRelations {
                implements: vec![trait_name.clone()],
                ..Default::default()
            };

            return Some(Symbol {
                name: format!("{} for {}", trait_name, type_name),
                qualified_name: format!("impl {} for {}", trait_name, type_name),
                kind: SymbolKind::Type,
                file_path: file_path.to_string(),
                start_line: line_num,
                end_line: line_num,
                signature: Some(line.to_string()),
                containing_type: Some(type_name),
                visibility: Visibility::Public,
                chunk_ids: vec![],
                relations,
            });
        }

        // impl Type (inherent implementation)
        let type_name = self.extract_type_with_generics(rest);
        if type_name.is_empty() {
            return None;
        }

        Some(Symbol {
            name: format!("impl {}", type_name),
            qualified_name: format!("impl {}", type_name),
            kind: SymbolKind::Type,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: Some(type_name),
            visibility: Visibility::Public,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    /// Extract type name potentially with generics (e.g., "From<T>" from "From<T>")
    fn extract_type_with_generics(&self, text: &str) -> String {
        let text = text.trim();

        // Handle leading generics like "<T>" in "impl<T> From<T>"
        let text = if text.starts_with('<') {
            if let Some(end) = self.find_matching_bracket(text, '<', '>') {
                text[end + 1..].trim()
            } else {
                text
            }
        } else {
            text
        };

        // Find the identifier and optional generic parameters
        let mut result = String::new();
        let mut chars = text.chars().peekable();

        // Get identifier
        while let Some(&c) = chars.peek() {
            if c.is_alphanumeric() || c == '_' || c == ':' {
                result.push(c);
                chars.next();
            } else {
                break;
            }
        }

        // Check for generic parameters
        if chars.peek() == Some(&'<') {
            let remaining: String = chars.collect();
            if let Some(end) = self.find_matching_bracket(&remaining, '<', '>') {
                result.push_str(&remaining[..=end]);
            }
        }

        // Strip trailing whitespace and punctuation
        result.trim_end_matches(['{', ' ', '\t']).to_string()
    }

    /// Find matching closing bracket, handling nested brackets
    fn find_matching_bracket(&self, text: &str, open: char, close: char) -> Option<usize> {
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

    fn parse_rust_mod(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let (visibility, rest) = self.extract_rust_visibility(line);

        if !rest.starts_with("mod ") {
            return None;
        }

        let rest = &rest[4..];
        let name = self.extract_identifier(rest)?;

        if name.len() < self.min_name_length {
            return None;
        }

        Some(Symbol {
            name: name.clone(),
            qualified_name: name,
            kind: SymbolKind::Module,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn parse_rust_const(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let (visibility, rest) = self.extract_rust_visibility(line);

        if !rest.starts_with("const ") {
            return None;
        }

        let rest = &rest[6..];
        let name_end = rest.find(':')?;
        let name = rest[..name_end].trim();

        if name.len() < self.min_name_length {
            return None;
        }

        Some(Symbol {
            name: name.to_string(),
            qualified_name: name.to_string(),
            kind: SymbolKind::Constant,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn extract_rust_visibility<'a>(&self, line: &'a str) -> (Visibility, &'a str) {
        if let Some(rest) = line.strip_prefix("pub(crate) ") {
            (Visibility::Crate, rest)
        } else if let Some(rest) = line.strip_prefix("pub(super) ") {
            (Visibility::Internal, rest)
        } else if let Some(rest) = line.strip_prefix("pub ") {
            (Visibility::Public, rest)
        } else {
            (Visibility::Private, line)
        }
    }

    fn extract_python_symbols(&self, content: &str, file_path: &Path, offset: u32) -> Vec<Symbol> {
        let mut symbols = vec![];
        let file_path_str = file_path.to_string_lossy().to_string();

        for (line_num, line) in content.lines().enumerate() {
            let trimmed = line.trim();
            let absolute_line = offset + line_num as u32 + 1;

            // Functions: def name( or async def name(
            if let Some(symbol) = self.parse_python_fn(trimmed, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }

            // Classes: class Name
            if let Some(symbol) = self.parse_python_class(trimmed, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }
        }

        symbols
    }

    fn parse_python_fn(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let fn_start = if line.starts_with("async def ") {
            Some(10)
        } else if line.starts_with("def ") {
            Some(4)
        } else {
            None
        }?;

        let rest = &line[fn_start..];
        let name_end = rest.find('(')?;
        let name = rest[..name_end].trim();

        if name.len() < self.min_name_length || name.starts_with('_') && name != "__init__" {
            return None;
        }

        let visibility = if name.starts_with("__") && !name.ends_with("__") {
            Visibility::Private
        } else if name.starts_with('_') {
            Visibility::Protected
        } else {
            Visibility::Public
        };

        Some(Symbol {
            name: name.to_string(),
            qualified_name: name.to_string(),
            kind: SymbolKind::Function,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn parse_python_class(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        if !line.starts_with("class ") {
            return None;
        }

        let rest = &line[6..];
        let paren_idx = rest.find('(');
        let colon_idx = rest.find(':');
        let name_end = match (paren_idx, colon_idx) {
            (Some(p), Some(c)) => p.min(c),
            (Some(p), None) => p,
            (None, Some(c)) => c,
            (None, None) => rest.len(),
        };
        let name = rest[..name_end].trim();

        if name.len() < self.min_name_length {
            return None;
        }

        // Extract base classes for inheritance tracking
        let mut relations = SymbolRelations::default();
        if let Some(paren_start) = paren_idx {
            if let Some(paren_end) = rest[paren_start..].find(')') {
                let bases = &rest[paren_start + 1..paren_start + paren_end];
                let base_classes: Vec<String> = bases
                    .split(',')
                    .map(|b| b.trim())
                    .filter(|b| !b.is_empty() && !b.starts_with("metaclass"))
                    .map(|b| {
                        // Handle generic bases like Generic[T]
                        if let Some(bracket_idx) = b.find('[') {
                            b[..bracket_idx].trim().to_string()
                        } else {
                            b.to_string()
                        }
                    })
                    .collect();

                if !base_classes.is_empty() {
                    // First base class is the primary parent (extends)
                    if base_classes.len() == 1 {
                        relations.extends = Some(base_classes[0].clone());
                    }
                    // All bases go into implements for protocol/ABC tracking
                    relations.implements = base_classes;
                }
            }
        }

        Some(Symbol {
            name: name.to_string(),
            qualified_name: name.to_string(),
            kind: SymbolKind::Class,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility: Visibility::Public,
            chunk_ids: vec![],
            relations,
        })
    }

    fn extract_typescript_symbols(
        &self,
        content: &str,
        file_path: &Path,
        offset: u32,
    ) -> Vec<Symbol> {
        let mut symbols = vec![];
        let file_path_str = file_path.to_string_lossy().to_string();

        for (line_num, line) in content.lines().enumerate() {
            let trimmed = line.trim();
            let absolute_line = offset + line_num as u32 + 1;

            // Functions: function name(, async function name(, export function name(
            if let Some(symbol) = self.parse_ts_function(trimmed, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }

            // Arrow functions with export: export const name =
            if let Some(symbol) = self.parse_ts_arrow_fn(trimmed, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }

            // Classes: class Name, export class Name
            if let Some(symbol) = self.parse_ts_class(trimmed, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }

            // Interfaces: interface Name, export interface Name
            if let Some(symbol) = self.parse_ts_interface(trimmed, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }

            // Types: type Name =, export type Name =
            if let Some(symbol) = self.parse_ts_type(trimmed, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }
        }

        symbols
    }

    fn parse_ts_function(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let (visibility, rest) = if let Some(rest) = line.strip_prefix("export ") {
            (Visibility::Public, rest)
        } else {
            (Visibility::Private, line)
        };

        let fn_start = if rest.starts_with("async function ") {
            Some(15)
        } else if rest.starts_with("function ") {
            Some(9)
        } else {
            None
        }?;

        let rest = &rest[fn_start..];
        let name_end = rest.find('(')?;
        let name = rest[..name_end].trim();

        if name.len() < self.min_name_length {
            return None;
        }

        Some(Symbol {
            name: name.to_string(),
            qualified_name: name.to_string(),
            kind: SymbolKind::Function,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn parse_ts_arrow_fn(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let (visibility, rest) = if let Some(rest) = line.strip_prefix("export ") {
            (Visibility::Public, rest)
        } else {
            (Visibility::Private, line)
        };

        if !rest.starts_with("const ") {
            return None;
        }

        let rest = &rest[6..];
        let eq_idx = rest.find('=')?;
        let name = rest[..eq_idx].trim();

        // Check if it's an arrow function
        if !rest.contains("=>") && !rest.contains("function") {
            return None;
        }

        if name.len() < self.min_name_length {
            return None;
        }

        Some(Symbol {
            name: name.to_string(),
            qualified_name: name.to_string(),
            kind: SymbolKind::Function,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn parse_ts_class(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let (visibility, rest) = if let Some(rest) = line.strip_prefix("export ") {
            (Visibility::Public, rest)
        } else {
            (Visibility::Private, line)
        };

        if !rest.starts_with("class ") {
            return None;
        }

        let rest = &rest[6..];
        let name = self.extract_identifier(rest)?;

        if name.len() < self.min_name_length {
            return None;
        }

        // Extract inheritance relationships (extends/implements)
        let mut relations = SymbolRelations::default();

        // Find "extends" clause
        if let Some(extends_idx) = rest.to_lowercase().find(" extends ") {
            let after_extends = &rest[extends_idx + 9..];
            let end_idx = after_extends
                .find([' ', '{', '<'])
                .unwrap_or(after_extends.len());
            let parent_class = after_extends[..end_idx].trim();
            if !parent_class.is_empty() {
                relations.extends = Some(parent_class.to_string());
            }
        }

        // Find "implements" clause
        if let Some(impl_idx) = rest.to_lowercase().find(" implements ") {
            let after_impl = &rest[impl_idx + 12..];
            let end_idx = after_impl.find('{').unwrap_or(after_impl.len());
            let interfaces: Vec<String> = after_impl[..end_idx]
                .split(',')
                .map(|i| i.trim())
                .filter(|i| !i.is_empty())
                .map(|i| {
                    // Remove generic parameters for cleaner interface names
                    if let Some(bracket_idx) = i.find('<') {
                        i[..bracket_idx].trim().to_string()
                    } else {
                        i.to_string()
                    }
                })
                .collect();

            if !interfaces.is_empty() {
                relations.implements = interfaces;
            }
        }

        Some(Symbol {
            name: name.clone(),
            qualified_name: name,
            kind: SymbolKind::Class,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations,
        })
    }

    fn parse_ts_interface(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let (visibility, rest) = if let Some(rest) = line.strip_prefix("export ") {
            (Visibility::Public, rest)
        } else {
            (Visibility::Private, line)
        };

        if !rest.starts_with("interface ") {
            return None;
        }

        let rest = &rest[10..];
        let name = self.extract_identifier(rest)?;

        if name.len() < self.min_name_length {
            return None;
        }

        // Extract interface extension (extends)
        let mut relations = SymbolRelations::default();
        if let Some(extends_idx) = rest.to_lowercase().find(" extends ") {
            let after_extends = &rest[extends_idx + 9..];
            let end_idx = after_extends.find('{').unwrap_or(after_extends.len());
            let parent_interfaces: Vec<String> = after_extends[..end_idx]
                .split(',')
                .map(|i| i.trim())
                .filter(|i| !i.is_empty())
                .map(|i| {
                    if let Some(bracket_idx) = i.find('<') {
                        i[..bracket_idx].trim().to_string()
                    } else {
                        i.to_string()
                    }
                })
                .collect();

            if !parent_interfaces.is_empty() {
                relations.extends = Some(parent_interfaces[0].clone());
                if parent_interfaces.len() > 1 {
                    relations.implements = parent_interfaces;
                }
            }
        }

        Some(Symbol {
            name: name.clone(),
            qualified_name: name,
            kind: SymbolKind::Interface,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations,
        })
    }

    fn parse_ts_type(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let (visibility, rest) = if let Some(rest) = line.strip_prefix("export ") {
            (Visibility::Public, rest)
        } else {
            (Visibility::Private, line)
        };

        if !rest.starts_with("type ") {
            return None;
        }

        let rest = &rest[5..];
        let name_end = rest.find(|c: char| c == '=' || c == '<' || c.is_whitespace())?;
        let name = rest[..name_end].trim();

        if name.len() < self.min_name_length {
            return None;
        }

        Some(Symbol {
            name: name.to_string(),
            qualified_name: name.to_string(),
            kind: SymbolKind::Type,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn extract_go_symbols(&self, content: &str, file_path: &Path, offset: u32) -> Vec<Symbol> {
        let mut symbols = vec![];
        let file_path_str = file_path.to_string_lossy().to_string();

        for (line_num, line) in content.lines().enumerate() {
            let trimmed = line.trim();
            let absolute_line = offset + line_num as u32 + 1;

            // Functions: func name( or func (receiver) name(
            if let Some(symbol) = self.parse_go_func(trimmed, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }

            // Types: type Name struct/interface
            if let Some(symbol) = self.parse_go_type(trimmed, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }
        }

        symbols
    }

    fn parse_go_func(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        if !line.starts_with("func ") {
            return None;
        }

        let rest = &line[5..];

        // Method: func (r *Receiver) name(
        let (name, containing_type) = if rest.starts_with('(') {
            let receiver_end = rest.find(')')?;
            let after_receiver = rest[receiver_end + 1..].trim();
            let name_end = after_receiver.find('(')?;
            let name = after_receiver[..name_end].trim();

            // Extract receiver type
            let receiver = &rest[1..receiver_end];
            let type_name = receiver.split_whitespace().last()?.trim_start_matches('*');

            (name, Some(type_name.to_string()))
        } else {
            let name_end = rest.find('(')?;
            (rest[..name_end].trim(), None)
        };

        if name.len() < self.min_name_length {
            return None;
        }

        let visibility = if name.chars().next()?.is_uppercase() {
            Visibility::Public
        } else {
            Visibility::Private
        };

        let kind = if containing_type.is_some() {
            SymbolKind::Method
        } else {
            SymbolKind::Function
        };

        Some(Symbol {
            name: name.to_string(),
            qualified_name: if let Some(ref ct) = containing_type {
                format!("{}.{}", ct, name)
            } else {
                name.to_string()
            },
            kind,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type,
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn parse_go_type(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        if !line.starts_with("type ") {
            return None;
        }

        let rest = &line[5..];
        let parts: Vec<&str> = rest.split_whitespace().collect();

        if parts.len() < 2 {
            return None;
        }

        let name = parts[0];
        let type_keyword = parts[1];

        if name.len() < self.min_name_length {
            return None;
        }

        let kind = match type_keyword {
            "struct" => SymbolKind::Struct,
            "interface" => SymbolKind::Interface,
            _ => SymbolKind::Type,
        };

        let visibility = if name.chars().next()?.is_uppercase() {
            Visibility::Public
        } else {
            Visibility::Private
        };

        Some(Symbol {
            name: name.to_string(),
            qualified_name: name.to_string(),
            kind,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn extract_java_symbols(&self, content: &str, file_path: &Path, offset: u32) -> Vec<Symbol> {
        let mut symbols = vec![];
        let file_path_str = file_path.to_string_lossy().to_string();

        for (line_num, line) in content.lines().enumerate() {
            let trimmed = line.trim();
            let absolute_line = offset + line_num as u32 + 1;

            // Classes: public class Name, class Name
            if let Some(symbol) = self.parse_java_class(trimmed, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }

            // Interfaces: public interface Name
            if let Some(symbol) = self.parse_java_interface(trimmed, &file_path_str, absolute_line)
            {
                symbols.push(symbol);
            }

            // Methods: public void name(, private String name(
            if let Some(symbol) = self.parse_java_method(trimmed, &file_path_str, absolute_line) {
                symbols.push(symbol);
            }
        }

        symbols
    }

    fn parse_java_class(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let (visibility, rest) = self.extract_java_visibility(line);

        // Skip abstract, final, static modifiers
        let rest = self.skip_java_modifiers(rest);

        if !rest.starts_with("class ") {
            return None;
        }

        let rest = &rest[6..];
        let name = self.extract_identifier(rest)?;

        if name.len() < self.min_name_length {
            return None;
        }

        Some(Symbol {
            name: name.clone(),
            qualified_name: name,
            kind: SymbolKind::Class,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn parse_java_interface(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let (visibility, rest) = self.extract_java_visibility(line);

        if !rest.starts_with("interface ") {
            return None;
        }

        let rest = &rest[10..];
        let name = self.extract_identifier(rest)?;

        if name.len() < self.min_name_length {
            return None;
        }

        Some(Symbol {
            name: name.clone(),
            qualified_name: name,
            kind: SymbolKind::Interface,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn parse_java_method(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        // Skip lines that don't look like method declarations
        if !line.contains('(')
            || line.contains("new ")
            || line.starts_with("if ")
            || line.starts_with("for ")
            || line.starts_with("while ")
        {
            return None;
        }

        let (visibility, rest) = self.extract_java_visibility(line);
        let rest = self.skip_java_modifiers(rest);

        // Look for pattern: Type methodName(
        let paren_idx = rest.find('(')?;
        let before_paren = &rest[..paren_idx];

        // Split by whitespace, last item is method name
        let parts: Vec<&str> = before_paren.split_whitespace().collect();
        if parts.len() < 2 {
            return None;
        }

        let name = parts.last()?;

        // Skip constructors (they match class name pattern)
        if name.chars().next()?.is_uppercase() {
            return None;
        }

        if name.len() < self.min_name_length {
            return None;
        }

        Some(Symbol {
            name: name.to_string(),
            qualified_name: name.to_string(),
            kind: SymbolKind::Method,
            file_path: file_path.to_string(),
            start_line: line_num,
            end_line: line_num,
            signature: Some(line.to_string()),
            containing_type: None,
            visibility,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        })
    }

    fn extract_java_visibility<'a>(&self, line: &'a str) -> (Visibility, &'a str) {
        if let Some(rest) = line.strip_prefix("public ") {
            (Visibility::Public, rest)
        } else if let Some(rest) = line.strip_prefix("private ") {
            (Visibility::Private, rest)
        } else if let Some(rest) = line.strip_prefix("protected ") {
            (Visibility::Protected, rest)
        } else {
            (Visibility::Internal, line)
        }
    }

    fn skip_java_modifiers<'a>(&self, line: &'a str) -> &'a str {
        let modifiers = ["static ", "final ", "abstract ", "synchronized ", "native "];
        let mut rest = line;

        loop {
            let mut found = false;
            for modifier in &modifiers {
                if rest.starts_with(*modifier) {
                    rest = &rest[modifier.len()..];
                    found = true;
                    break;
                }
            }
            if !found {
                break;
            }
        }

        rest
    }

    fn extract_identifier(&self, text: &str) -> Option<String> {
        let mut chars = text.chars().peekable();

        // Skip leading whitespace
        while chars.peek().map(|c| c.is_whitespace()).unwrap_or(false) {
            chars.next();
        }

        // Collect identifier characters
        let name: String = chars
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();

        if name.is_empty() {
            None
        } else {
            Some(name)
        }
    }

    fn extract_signature(&self, line: &str) -> String {
        // Clean up the signature by removing trailing {
        let trimmed = line.trim_end_matches(['{', ' ']);
        trimmed.to_string()
    }
}

impl WithIndexingDefaults for SymbolExtractor {}

#[async_trait::async_trait]
impl Transformer for SymbolExtractor {
    async fn transform_node(&self, mut node: Node) -> Result<Node> {
        let file_path = node.path.clone();
        let content = &node.chunk;

        // Get start line from metadata if available (stored as i64)
        let start_line_offset = node
            .metadata
            .get("start_line")
            .and_then(|v| v.as_i64())
            .map(|n| n as u32)
            .unwrap_or(0);

        let mut symbols = self.extract_symbols(content, &file_path, start_line_offset);

        // Phase 2: Extract function calls and populate relations
        if self.extract_calls {
            let calls = self
                .call_extractor
                .extract_calls(content, &file_path, start_line_offset);

            // Associate calls with the symbols that contain them
            for symbol in &mut symbols {
                if matches!(symbol.kind, SymbolKind::Function | SymbolKind::Method) {
                    // Find calls within this symbol's line range
                    let symbol_calls: Vec<String> = calls
                        .iter()
                        .filter(|call| {
                            call.line >= symbol.start_line && call.line <= symbol.end_line + 20
                        })
                        .map(|call| call.callee.clone())
                        .collect();

                    symbol.relations.calls = symbol_calls;
                }
            }

            // Store extracted calls for later processing (building reverse index)
            if !calls.is_empty() {
                let calls_json = serde_json::to_string(&calls)?;
                node.metadata.insert(
                    "extracted_calls".to_string(),
                    serde_json::Value::String(calls_json),
                );

                tracing::debug!(
                    "Extracted {} calls from {}",
                    calls.len(),
                    file_path.display()
                );
            }
        }

        if !symbols.is_empty() {
            // Store symbols as JSON in metadata for later processing
            let symbols_json = serde_json::to_string(&symbols)?;
            node.metadata.insert(
                "extracted_symbols".to_string(),
                serde_json::Value::String(symbols_json),
            );

            tracing::debug!(
                "Extracted {} symbols from {}",
                symbols.len(),
                file_path.display()
            );
        }

        Ok(node)
    }

    fn concurrency(&self) -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_extract_rust_function() {
        let extractor = SymbolExtractor::new();
        let content = r#"
pub fn authenticate(token: &str) -> Result<User> {
    // ...
}

fn private_helper() {
    // ...
}

pub async fn async_handler(req: Request) -> Response {
    // ...
}
"#;

        let symbols = extractor.extract_rust_symbols(content, &PathBuf::from("src/auth.rs"), 0);

        assert_eq!(symbols.len(), 3);
        assert_eq!(symbols[0].name, "authenticate");
        assert_eq!(symbols[0].visibility, Visibility::Public);
        assert_eq!(symbols[1].name, "private_helper");
        assert_eq!(symbols[1].visibility, Visibility::Private);
        assert_eq!(symbols[2].name, "async_handler");
    }

    #[test]
    fn test_extract_rust_struct() {
        let extractor = SymbolExtractor::new();
        let content = r#"
pub struct User {
    name: String,
}

struct InternalData {
    value: i32,
}
"#;

        let symbols = extractor.extract_rust_symbols(content, &PathBuf::from("src/models.rs"), 0);

        assert_eq!(symbols.len(), 2);
        assert_eq!(symbols[0].name, "User");
        assert_eq!(symbols[0].kind, SymbolKind::Struct);
        assert_eq!(symbols[1].name, "InternalData");
    }

    #[test]
    fn test_extract_python_function() {
        let extractor = SymbolExtractor::new();
        let content = r#"
def process_data(items):
    pass

async def fetch_remote(url):
    pass

class DataProcessor:
    def __init__(self):
        pass
"#;

        let symbols = extractor.extract_python_symbols(content, &PathBuf::from("processor.py"), 0);

        assert_eq!(symbols.len(), 4);
        assert_eq!(symbols[0].name, "process_data");
        assert_eq!(symbols[1].name, "fetch_remote");
        assert_eq!(symbols[2].name, "DataProcessor");
        assert_eq!(symbols[2].kind, SymbolKind::Class);
    }

    #[test]
    fn test_extract_typescript_symbols() {
        let extractor = SymbolExtractor::new();
        let content = r#"
export function authenticate(token: string): User {
    // ...
}

export const handler = async (req: Request) => {
    // ...
};

export class AuthService {
    // ...
}

export interface UserProfile {
    // ...
}

export type UserId = string;
"#;

        let symbols = extractor.extract_typescript_symbols(content, &PathBuf::from("auth.ts"), 0);

        assert_eq!(symbols.len(), 5);
        assert_eq!(symbols[0].name, "authenticate");
        assert_eq!(symbols[1].name, "handler");
        assert_eq!(symbols[2].name, "AuthService");
        assert_eq!(symbols[2].kind, SymbolKind::Class);
        assert_eq!(symbols[3].name, "UserProfile");
        assert_eq!(symbols[3].kind, SymbolKind::Interface);
        assert_eq!(symbols[4].name, "UserId");
        assert_eq!(symbols[4].kind, SymbolKind::Type);
    }

    #[test]
    fn test_extract_go_symbols() {
        let extractor = SymbolExtractor::new();
        let content = r#"
func ProcessData(items []Item) error {
    return nil
}

func (s *Service) Handle(req Request) Response {
    return Response{}
}

type Service struct {
    db Database
}

type Handler interface {
    Handle(Request) Response
}
"#;

        let symbols = extractor.extract_go_symbols(content, &PathBuf::from("service.go"), 0);

        assert_eq!(symbols.len(), 4);
        assert_eq!(symbols[0].name, "ProcessData");
        assert_eq!(symbols[0].visibility, Visibility::Public);
        assert_eq!(symbols[1].name, "Handle");
        assert_eq!(symbols[1].kind, SymbolKind::Method);
        assert_eq!(symbols[1].containing_type, Some("Service".to_string()));
        assert_eq!(symbols[2].name, "Service");
        assert_eq!(symbols[2].kind, SymbolKind::Struct);
        assert_eq!(symbols[3].name, "Handler");
        assert_eq!(symbols[3].kind, SymbolKind::Interface);
    }

    // Phase 4: Type Hierarchy Tests

    #[test]
    fn test_extract_rust_trait_impl() {
        let extractor = SymbolExtractor::new();
        let content = r#"
impl Display for User {
    fn fmt(&self, f: &mut Formatter) -> Result {
        write!(f, "{}")
    }
}

impl From<String> for UserId {
    fn from(s: String) -> Self {
        UserId(s)
    }
}

impl<T: Clone> Iterator for MyIter<T> {
    type Item = T;
}
"#;

        let symbols = extractor.extract_rust_symbols(content, &PathBuf::from("src/display.rs"), 0);

        // Should find impl blocks
        let impl_symbols: Vec<_> = symbols
            .iter()
            .filter(|s| s.qualified_name.starts_with("impl"))
            .collect();

        assert!(
            impl_symbols.len() >= 3,
            "Should extract at least 3 impl blocks"
        );

        // Check Display impl
        let display_impl = impl_symbols
            .iter()
            .find(|s| s.qualified_name.contains("Display"))
            .expect("Should find Display impl");
        assert!(display_impl
            .relations
            .implements
            .contains(&"Display".to_string()));
        assert_eq!(display_impl.containing_type, Some("User".to_string()));

        // Check From impl
        let from_impl = impl_symbols
            .iter()
            .find(|s| s.qualified_name.contains("From"))
            .expect("Should find From impl");
        assert!(from_impl
            .relations
            .implements
            .iter()
            .any(|i| i.contains("From")));
    }

    #[test]
    fn test_extract_rust_impl_with_generics() {
        let extractor = SymbolExtractor::new();
        let content = r#"
impl<T> From<Vec<T>> for MyCollection<T> {
    fn from(v: Vec<T>) -> Self {
        MyCollection(v)
    }
}
"#;

        let symbols =
            extractor.extract_rust_symbols(content, &PathBuf::from("src/collection.rs"), 0);

        let impl_symbol = symbols
            .iter()
            .find(|s| s.qualified_name.contains("From"))
            .expect("Should find impl From");

        // Should capture the generic trait name
        assert!(impl_symbol
            .relations
            .implements
            .iter()
            .any(|i| i.contains("From")));
    }

    #[test]
    fn test_extract_python_class_inheritance() {
        let extractor = SymbolExtractor::new();
        let content = r#"
class Animal:
    pass

class Dog(Animal):
    pass

class ServiceDog(Dog, Trainable):
    pass

class DataModel(BaseModel, Generic[T]):
    pass
"#;

        let symbols = extractor.extract_python_symbols(content, &PathBuf::from("models.py"), 0);

        assert_eq!(symbols.len(), 4);

        // Dog extends Animal
        let dog = symbols.iter().find(|s| s.name == "Dog").unwrap();
        assert_eq!(dog.relations.extends, Some("Animal".to_string()));
        assert!(dog.relations.implements.contains(&"Animal".to_string()));

        // ServiceDog extends Dog, implements Trainable
        let service_dog = symbols.iter().find(|s| s.name == "ServiceDog").unwrap();
        assert!(service_dog
            .relations
            .implements
            .contains(&"Dog".to_string()));
        assert!(service_dog
            .relations
            .implements
            .contains(&"Trainable".to_string()));

        // DataModel - Generic base class should have Generic stripped
        let data_model = symbols.iter().find(|s| s.name == "DataModel").unwrap();
        assert!(data_model
            .relations
            .implements
            .contains(&"BaseModel".to_string()));
        assert!(data_model
            .relations
            .implements
            .contains(&"Generic".to_string()));
    }

    #[test]
    fn test_extract_typescript_class_extends_implements() {
        let extractor = SymbolExtractor::new();
        let content = r#"
export class UserService extends BaseService implements IUserService, ILoggable {
    // ...
}

export class AdminService extends UserService {
    // ...
}

export interface IUserService extends IService {
    // ...
}
"#;

        let symbols =
            extractor.extract_typescript_symbols(content, &PathBuf::from("services.ts"), 0);

        // UserService
        let user_service = symbols.iter().find(|s| s.name == "UserService").unwrap();
        assert_eq!(
            user_service.relations.extends,
            Some("BaseService".to_string())
        );
        assert!(user_service
            .relations
            .implements
            .contains(&"IUserService".to_string()));
        assert!(user_service
            .relations
            .implements
            .contains(&"ILoggable".to_string()));

        // AdminService
        let admin_service = symbols.iter().find(|s| s.name == "AdminService").unwrap();
        assert_eq!(
            admin_service.relations.extends,
            Some("UserService".to_string())
        );

        // IUserService interface
        let i_user_service = symbols.iter().find(|s| s.name == "IUserService").unwrap();
        assert_eq!(
            i_user_service.relations.extends,
            Some("IService".to_string())
        );
    }

    #[test]
    fn test_extract_types_disabled() {
        let extractor = SymbolExtractor::with_settings(true, false); // extract_types = false
        let content = r#"
impl Display for User {
    fn fmt(&self, f: &mut Formatter) -> Result {
        write!(f, "{}")
    }
}

pub fn helper() {}
"#;

        let symbols = extractor.extract_rust_symbols(content, &PathBuf::from("src/lib.rs"), 0);

        // Should not extract impl blocks when extract_types is false
        let impl_count = symbols
            .iter()
            .filter(|s| s.qualified_name.starts_with("impl"))
            .count();
        assert_eq!(
            impl_count, 0,
            "Should not extract impl blocks when extract_types is false"
        );

        // Should still extract functions
        assert!(symbols.iter().any(|s| s.name == "helper"));
    }

    #[test]
    fn test_extract_rust_fn_multiline_signature() {
        let extractor = SymbolExtractor::new();
        let content = r#"
    fn render_pages_to_images(
        &self,
        bytes: &[u8],
    ) -> Result<()> {
    }
"#;

        let symbols = extractor.extract_rust_symbols(content, &PathBuf::from("src/pdf.rs"), 0);

        assert!(
            symbols.iter().any(|s| s.name == "render_pages_to_images"),
            "Expected render_pages_to_images, found: {:?}",
            symbols.iter().map(|s| &s.name).collect::<Vec<_>>()
        );
    }
}
