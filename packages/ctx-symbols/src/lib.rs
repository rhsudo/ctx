//! ctx-symbols: Symbol analysis plugin for ctx
//!
//! This library provides code intelligence features:
//! - Symbol definitions and references tracking
//! - Call graph analysis (callers/callees)
//! - Type hierarchy analysis
//! - Impact analysis for refactoring
//!
//! # Example
//!
//! ```no_run
//! use ctx_symbols::{SymbolIndex, SymbolKind, SymbolQuery};
//! use ctx_core::config::Config;
//!
//! # async fn example() -> anyhow::Result<()> {
//! let config = Config::load(None)?;
//! let index = SymbolIndex::new(config, "my-project").await?;
//!
//! // Search for symbols
//! let query = SymbolQuery::new().name("my_function").kind(SymbolKind::Function);
//! let results = index.search(&query).await?;
//! # Ok(())
//! # }
//! ```

mod call_graph;
mod extractor;
mod index;
pub mod probe_adapter;
mod store;

pub mod commands;

pub use call_graph::{CallDirection, CallExtractor, CallGraphNode, CallSite};
pub use extractor::SymbolExtractor;
pub use index::{SymbolIndex, SymbolIndexStats, SymbolQuery};
pub use probe_adapter::ProbeSymbolAdapter;
pub use store::SymbolStore;

use serde::{Deserialize, Serialize};

/// A code symbol (function, class, struct, trait, etc.)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Symbol {
    /// Simple name (e.g., "authenticate")
    pub name: String,

    /// Fully qualified name (e.g., "AuthService::authenticate")
    pub qualified_name: String,

    /// Type of symbol
    pub kind: SymbolKind,

    /// File path where the symbol is defined
    pub file_path: String,

    /// Starting line number (1-based)
    pub start_line: u32,

    /// Ending line number (1-based)
    pub end_line: u32,

    /// Function/method signature or type definition
    pub signature: Option<String>,

    /// Parent type for methods (e.g., "AuthService" for AuthService::authenticate)
    pub containing_type: Option<String>,

    /// Visibility modifier (public, private, etc.)
    pub visibility: Visibility,

    /// IDs of chunks that contain this symbol
    pub chunk_ids: Vec<String>,

    /// Relations to other symbols (populated in Phase 2+)
    #[serde(default)]
    pub relations: SymbolRelations,
}

/// Types of code symbols
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum SymbolKind {
    Function,
    Method,
    Class,
    Struct,
    Trait,
    Interface,
    Type,
    Constant,
    Variable,
    Module,
    Enum,
    EnumVariant,
    Field,
}

impl SymbolKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            SymbolKind::Function => "function",
            SymbolKind::Method => "method",
            SymbolKind::Class => "class",
            SymbolKind::Struct => "struct",
            SymbolKind::Trait => "trait",
            SymbolKind::Interface => "interface",
            SymbolKind::Type => "type",
            SymbolKind::Constant => "constant",
            SymbolKind::Variable => "variable",
            SymbolKind::Module => "module",
            SymbolKind::Enum => "enum",
            SymbolKind::EnumVariant => "enum_variant",
            SymbolKind::Field => "field",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "function" | "fn" => Some(SymbolKind::Function),
            "method" => Some(SymbolKind::Method),
            "class" => Some(SymbolKind::Class),
            "struct" => Some(SymbolKind::Struct),
            "trait" => Some(SymbolKind::Trait),
            "interface" => Some(SymbolKind::Interface),
            "type" => Some(SymbolKind::Type),
            "constant" | "const" => Some(SymbolKind::Constant),
            "variable" | "var" | "let" => Some(SymbolKind::Variable),
            "module" | "mod" => Some(SymbolKind::Module),
            "enum" => Some(SymbolKind::Enum),
            "enum_variant" | "variant" => Some(SymbolKind::EnumVariant),
            "field" => Some(SymbolKind::Field),
            _ => None,
        }
    }
}

impl std::fmt::Display for SymbolKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// Visibility/access modifiers for symbols
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Public,
    #[default]
    Private,
    Protected,
    Internal,
    Crate,
}

impl Visibility {
    pub fn as_str(&self) -> &'static str {
        match self {
            Visibility::Public => "public",
            Visibility::Private => "private",
            Visibility::Protected => "protected",
            Visibility::Internal => "internal",
            Visibility::Crate => "crate",
        }
    }
}

impl std::fmt::Display for Visibility {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// Relations between symbols (populated in later phases)
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SymbolRelations {
    /// Functions/methods this symbol calls (Phase 2)
    #[serde(default)]
    pub calls: Vec<String>,

    /// Functions/methods that call this symbol (Phase 2)
    #[serde(default)]
    pub called_by: Vec<String>,

    /// Traits/interfaces this type implements (Phase 4)
    #[serde(default)]
    pub implements: Vec<String>,

    /// Types that implement this trait/interface (Phase 4)
    #[serde(default)]
    pub implemented_by: Vec<String>,

    /// Parent type this type extends (Phase 4)
    #[serde(default)]
    pub extends: Option<String>,

    /// Types that extend this type (Phase 4)
    #[serde(default)]
    pub extended_by: Vec<String>,
}

/// Result of a symbol search
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolSearchResult {
    pub symbol: Symbol,
    pub score: f32,
    /// Source code context for the symbol
    pub context: Option<String>,
}

/// Type of impact a change has on a symbol
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ImpactType {
    /// Symbol directly calls the changed symbol
    DirectCaller,
    /// Symbol indirectly calls the changed symbol through other symbols
    TransitiveCaller,
    /// Symbol implements the changed trait/interface
    Implementor,
    /// Symbol extends the changed type
    Extender,
}

/// A symbol affected by a change
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AffectedSymbol {
    /// Qualified name of the affected symbol
    pub name: String,
    /// File path where the symbol is defined
    pub file_path: String,
    /// Line number of the symbol
    pub line: u32,
    /// Depth in the call chain from the original symbol
    pub depth: u32,
    /// How this symbol is affected
    pub impact_type: ImpactType,
}

/// Result of an impact analysis
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImpactAnalysisResult {
    /// The symbol being analyzed
    pub symbol: String,
    /// Symbols that directly call this symbol
    pub direct_callers: Vec<AffectedSymbol>,
    /// Symbols that transitively call this symbol
    pub transitive_callers: Vec<AffectedSymbol>,
    /// Files that would be affected by changes
    pub affected_files: Vec<String>,
    /// Impact score (0.0 - 1.0, higher = more impact)
    pub impact_score: f32,
}

/// Direction for type hierarchy traversal (Phase 4)
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TypeHierarchyDirection {
    /// Find types that this type inherits from (parents)
    Supertypes,
    /// Find types that inherit from this type (children)
    Subtypes,
    /// Find both supertypes and subtypes
    Both,
}

impl TypeHierarchyDirection {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "supertypes" | "super" | "up" | "parents" => Some(Self::Supertypes),
            "subtypes" | "sub" | "down" | "children" => Some(Self::Subtypes),
            "both" | "all" => Some(Self::Both),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Supertypes => "supertypes",
            Self::Subtypes => "subtypes",
            Self::Both => "both",
        }
    }
}

impl std::fmt::Display for TypeHierarchyDirection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// A node in the type hierarchy tree (Phase 4)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeHierarchyNode {
    /// Type name
    pub name: String,
    /// Symbol kind (class, struct, trait, interface, etc.)
    pub kind: Option<SymbolKind>,
    /// File path where the type is defined
    pub file_path: Option<String>,
    /// Line number of the definition
    pub line: Option<u32>,
    /// Child types in the hierarchy
    pub children: Vec<TypeHierarchyNode>,
    /// Depth in the hierarchy (0 = root)
    pub depth: u32,
}

/// Information about a generic type instantiation (Phase 4)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenericInstantiation {
    /// Full generic type (e.g., "Vec<String>")
    pub generic_type: String,
    /// Type arguments (e.g., ["String"] for Vec<String>)
    pub type_arguments: Vec<String>,
    /// File where this instantiation occurs
    pub file_path: String,
    /// Line number
    pub line: u32,
    /// Surrounding code context
    pub context: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_symbol_kind_roundtrip() {
        let kinds = vec![
            SymbolKind::Function,
            SymbolKind::Method,
            SymbolKind::Class,
            SymbolKind::Struct,
            SymbolKind::Trait,
        ];

        for kind in kinds {
            let s = kind.as_str();
            let parsed = SymbolKind::parse(s).unwrap();
            assert_eq!(kind, parsed);
        }
    }

    #[test]
    fn test_symbol_serialization() {
        let symbol = Symbol {
            name: "test_func".to_string(),
            qualified_name: "MyModule::test_func".to_string(),
            kind: SymbolKind::Function,
            file_path: "src/lib.rs".to_string(),
            start_line: 10,
            end_line: 20,
            signature: Some("fn test_func() -> Result<()>".to_string()),
            containing_type: Some("MyModule".to_string()),
            visibility: Visibility::Public,
            chunk_ids: vec!["chunk-1".to_string()],
            relations: SymbolRelations::default(),
        };

        let json = serde_json::to_string(&symbol).unwrap();
        let deserialized: Symbol = serde_json::from_str(&json).unwrap();
        assert_eq!(symbol, deserialized);
    }

    #[test]
    fn test_type_hierarchy_direction() {
        assert_eq!(
            TypeHierarchyDirection::parse("subtypes"),
            Some(TypeHierarchyDirection::Subtypes)
        );
        assert_eq!(
            TypeHierarchyDirection::parse("supertypes"),
            Some(TypeHierarchyDirection::Supertypes)
        );
        assert_eq!(
            TypeHierarchyDirection::parse("both"),
            Some(TypeHierarchyDirection::Both)
        );
        assert_eq!(TypeHierarchyDirection::parse("invalid"), None);
    }
}
