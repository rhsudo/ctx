//! Symbol extraction from source code using tree-sitter
//!
//! This transformer extracts symbol definitions (functions, classes, structs, etc.)
//! and function calls from code chunks during the indexing pipeline.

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
            call_extractor: CallExtractor::new(),
        }
    }

    /// Create extractor with custom settings
    pub fn with_settings(extract_calls: bool) -> Self {
        Self {
            min_name_length: 2,
            extract_calls,
            call_extractor: CallExtractor::new(),
        }
    }

    /// Extract symbols from a code chunk based on file extension
    pub fn extract_symbols(&self, content: &str, file_path: &Path, start_line_offset: u32) -> Vec<Symbol> {
        let extension = file_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");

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

        for (line_num, line) in content.lines().enumerate() {
            let line = line.trim();
            let absolute_line = offset + line_num as u32 + 1;

            // Functions: pub fn name(...) or fn name(...)
            if let Some(symbol) = self.parse_rust_fn(line, &file_path_str, absolute_line) {
                symbols.push(symbol);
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

            // Impl blocks: impl Name or impl Trait for Name
            if let Some(symbol) = self.parse_rust_impl(line, &file_path_str, absolute_line) {
                symbols.push(symbol);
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

        // impl Trait for Type
        if let Some(for_idx) = rest.find(" for ") {
            let trait_name = self.extract_identifier(&rest[..for_idx])?;
            let type_name = self.extract_identifier(&rest[for_idx + 5..])?;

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
                relations: SymbolRelations::default(),
            });
        }

        // impl Type
        let type_name = self.extract_identifier(rest)?;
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
        if line.starts_with("pub(crate) ") {
            (Visibility::Crate, &line[11..])
        } else if line.starts_with("pub(super) ") {
            (Visibility::Internal, &line[11..])
        } else if line.starts_with("pub ") {
            (Visibility::Public, &line[4..])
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
        let name_end = rest.find(|c| c == '(' || c == ':').unwrap_or(rest.len());
        let name = rest[..name_end].trim();

        if name.len() < self.min_name_length {
            return None;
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
            relations: SymbolRelations::default(),
        })
    }

    fn extract_typescript_symbols(&self, content: &str, file_path: &Path, offset: u32) -> Vec<Symbol> {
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
        let (visibility, rest) = if line.starts_with("export ") {
            (Visibility::Public, &line[7..])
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
        let (visibility, rest) = if line.starts_with("export ") {
            (Visibility::Public, &line[7..])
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
        let (visibility, rest) = if line.starts_with("export ") {
            (Visibility::Public, &line[7..])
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

    fn parse_ts_interface(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let (visibility, rest) = if line.starts_with("export ") {
            (Visibility::Public, &line[7..])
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

    fn parse_ts_type(&self, line: &str, file_path: &str, line_num: u32) -> Option<Symbol> {
        let (visibility, rest) = if line.starts_with("export ") {
            (Visibility::Public, &line[7..])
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
            let type_name = receiver
                .split_whitespace()
                .last()?
                .trim_start_matches('*');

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
            if let Some(symbol) = self.parse_java_interface(trimmed, &file_path_str, absolute_line) {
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
        if !line.contains('(') || line.contains("new ") || line.starts_with("if ")
            || line.starts_with("for ") || line.starts_with("while ") {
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
        if line.starts_with("public ") {
            (Visibility::Public, &line[7..])
        } else if line.starts_with("private ") {
            (Visibility::Private, &line[8..])
        } else if line.starts_with("protected ") {
            (Visibility::Protected, &line[10..])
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
        let trimmed = line.trim_end_matches(|c| c == '{' || c == ' ');
        trimmed.to_string()
    }
}

impl WithIndexingDefaults for SymbolExtractor {}

#[async_trait::async_trait]
impl Transformer for SymbolExtractor {
    async fn transform_node(&self, mut node: Node) -> Result<Node> {
        let file_path = node.path.clone();
        let content = &node.chunk;

        // Get start line from metadata if available
        let start_line_offset = node
            .metadata
            .get("start_line")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);

        let mut symbols = self.extract_symbols(content, &file_path, start_line_offset);

        // Phase 2: Extract function calls and populate relations
        if self.extract_calls {
            let calls = self.call_extractor.extract_calls(content, &file_path, start_line_offset);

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
                node.metadata
                    .insert("extracted_calls".to_string(), serde_json::Value::String(calls_json));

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
            node.metadata
                .insert("extracted_symbols".to_string(), serde_json::Value::String(symbols_json));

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
}
