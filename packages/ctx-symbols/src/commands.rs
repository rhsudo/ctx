//! High-level commands for symbol operations
//!
//! This module provides the command implementations for the ctx-symbols CLI
//! and MCP server.

use anyhow::Result;
use ctx::config::Config;
use ctx::symbols::{
    CallGraphNode, GenericInstantiation, ImpactAnalysisResult, Symbol, SymbolIndex,
    SymbolIndexStats, SymbolKind, SymbolQuery, SymbolSearchResult, SymbolStore,
    TypeHierarchyDirection, TypeHierarchyNode,
};

/// Find symbols matching a query
pub async fn find_symbols(
    name: &str,
    kind: Option<SymbolKind>,
    file_path: Option<&str>,
    index_name: &str,
    limit: usize,
) -> Result<Vec<SymbolSearchResult>> {
    let config = Config::load(None)?;
    let index = SymbolIndex::new(config, index_name).await?;

    let mut query = SymbolQuery::new().name(name).limit(limit);

    if let Some(k) = kind {
        query = query.kind(k);
    }

    if let Some(path) = file_path {
        query = query.file(path);
    }

    index.search(&query).await
}

/// Find the definition of a symbol
pub async fn find_definition(name: &str, index_name: &str) -> Result<Option<Symbol>> {
    let config = Config::load(None)?;
    let index = SymbolIndex::new(config, index_name).await?;
    index.find_definition(name).await
}

/// Find references to a symbol
pub async fn find_references(
    name: &str,
    index_name: &str,
    limit: usize,
) -> Result<Vec<Symbol>> {
    let config = Config::load(None)?;
    let store = SymbolStore::new(config, index_name).await?;
    store.find_references_to(name, limit).await
}

/// Get symbols that call a given function/method
pub async fn get_callers(
    symbol_name: &str,
    index_name: &str,
    depth: u32,
) -> Result<CallGraphNode> {
    let config = Config::load(None)?;
    let store = SymbolStore::new(config, index_name).await?;
    store.get_callers(symbol_name, depth).await
}

/// Get functions/methods called by a given symbol
pub async fn get_callees(
    symbol_name: &str,
    index_name: &str,
    depth: u32,
) -> Result<CallGraphNode> {
    let config = Config::load(None)?;
    let store = SymbolStore::new(config, index_name).await?;
    store.get_callees(symbol_name, depth).await
}

/// Find implementations of a trait or interface
pub async fn find_implementations(
    trait_name: &str,
    index_name: &str,
    limit: usize,
) -> Result<Vec<Symbol>> {
    let config = Config::load(None)?;
    let store = SymbolStore::new(config, index_name).await?;
    store.find_implementations(trait_name, limit).await
}

/// Get type hierarchy (supertypes and/or subtypes)
pub async fn get_type_hierarchy(
    type_name: &str,
    index_name: &str,
    direction: TypeHierarchyDirection,
    depth: u32,
) -> Result<TypeHierarchyNode> {
    let config = Config::load(None)?;
    let store = SymbolStore::new(config, index_name).await?;
    store.get_type_hierarchy(type_name, direction, depth).await
}

/// Perform impact analysis on a symbol
pub async fn impact_analysis(
    symbol_name: &str,
    index_name: &str,
    depth: u32,
) -> Result<ImpactAnalysisResult> {
    let config = Config::load(None)?;
    let store = SymbolStore::new(config, index_name).await?;
    store.impact_analysis(symbol_name, depth).await
}

/// Find generic type instantiations
pub async fn find_generic_instantiations(
    generic_type: &str,
    index_name: &str,
    limit: usize,
) -> Result<Vec<GenericInstantiation>> {
    let config = Config::load(None)?;
    let store = SymbolStore::new(config, index_name).await?;
    store.find_generic_instantiations(generic_type, limit).await
}

/// Get symbols in a specific file
pub async fn symbols_in_file(file_path: &str, index_name: &str) -> Result<Vec<Symbol>> {
    let config = Config::load(None)?;
    let store = SymbolStore::new(config, index_name).await?;
    store.find_by_file(file_path, None).await
}

/// Get symbol index statistics
pub async fn get_stats(index_name: &str) -> Result<SymbolIndexStats> {
    let config = Config::load(None)?;
    let store = SymbolStore::new(config, index_name).await?;
    store.get_stats().await
}

/// Build reverse call index for existing symbols
pub async fn build_reverse_index(index_name: &str) -> Result<u64> {
    let config = Config::load(None)?;
    let store = SymbolStore::new(config, index_name).await?;
    store.build_reverse_call_index().await
}
