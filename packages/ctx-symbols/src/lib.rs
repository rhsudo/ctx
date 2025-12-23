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
//! use ctx_symbols::commands;
//!
//! # async fn example() -> anyhow::Result<()> {
//! // Find symbol definition
//! let definition = commands::find_definition("my_function", "my-project").await?;
//!
//! // Get call graph
//! let callers = commands::get_callers("my_function", "my-project", 2).await?;
//! # Ok(())
//! # }
//! ```

pub mod commands;

// Re-export symbol types from ctx for convenience
pub use ctx::symbols::{
    AffectedSymbol, CallDirection, CallExtractor, CallGraphNode, CallSite, GenericInstantiation,
    ImpactAnalysisResult, ImpactType, Symbol, SymbolExtractor, SymbolIndex, SymbolIndexStats,
    SymbolKind, SymbolQuery, SymbolRelations, SymbolSearchResult, SymbolStore,
    TypeHierarchyDirection, TypeHierarchyNode, Visibility,
};
