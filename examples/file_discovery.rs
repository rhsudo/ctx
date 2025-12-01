//! File discovery example
//!
//! This example demonstrates how to:
//! 1. Discover files using configurable patterns
//! 2. Filter by file types and ignore patterns
//! 3. Count and categorize discovered files
//!
//! This example runs without external services (no Qdrant needed).
//!
//! # Running this example
//!
//! ```bash
//! cargo run --example file_discovery -- /path/to/scan
//! # or scan current directory:
//! cargo run --example file_discovery
//! ```

use indexer::config::IndexingConfig;
use indexer::indexer::FileDiscovery;
use std::collections::HashMap;
use std::env;
use std::path::Path;

fn main() -> anyhow::Result<()> {
    println!("=== File Discovery Example ===\n");

    // Get path from command line args
    let args: Vec<String> = env::args().collect();
    let path = args.get(1).map(|s| s.as_str()).unwrap_or(".");

    println!("Scanning: {}\n", path);

    // Example 1: Default configuration
    println!("1. Using default file patterns:");
    let default_config = IndexingConfig::default();
    println!("   Include patterns: {:?}", default_config.file_patterns);
    println!("   Ignore patterns: {:?}", default_config.ignore_patterns);

    let discovery = FileDiscovery::new(default_config);
    let files = discovery.discover(Path::new(path))?;

    println!("   Found {} files", files.len());

    // Categorize by extension
    let mut by_extension: HashMap<String, usize> = HashMap::new();
    for file in &files {
        let ext = file
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("(none)")
            .to_string();
        *by_extension.entry(ext).or_default() += 1;
    }

    if !by_extension.is_empty() {
        println!("\n   By extension:");
        let mut sorted: Vec<_> = by_extension.iter().collect();
        sorted.sort_by(|a, b| b.1.cmp(a.1));
        for (ext, count) in sorted.iter().take(10) {
            println!("     .{}: {} files", ext, count);
        }
    }
    println!();

    // Example 2: Custom patterns (Rust only)
    println!("2. Custom patterns (Rust only):");
    let rust_config = IndexingConfig {
        file_patterns: vec!["*.rs".to_string()],
        ignore_patterns: vec![
            "target/".to_string(),
            ".git/".to_string(),
            "**/test_*.rs".to_string(),
        ],
        ..Default::default()
    };

    let rust_discovery = FileDiscovery::new(rust_config);
    let rust_files = rust_discovery.discover(Path::new(path))?;

    println!("   Found {} Rust files", rust_files.len());

    // Show sample files
    if !rust_files.is_empty() {
        println!("\n   Sample files:");
        for file in rust_files.iter().take(5) {
            println!("     - {}", file.display());
        }
        if rust_files.len() > 5 {
            println!("     ... and {} more", rust_files.len() - 5);
        }
    }
    println!();

    // Example 3: Web project patterns
    println!("3. Custom patterns (Web project):");
    let web_config = IndexingConfig {
        file_patterns: vec![
            "*.ts".to_string(),
            "*.tsx".to_string(),
            "*.js".to_string(),
            "*.jsx".to_string(),
            "*.vue".to_string(),
            "*.svelte".to_string(),
            "*.css".to_string(),
            "*.scss".to_string(),
        ],
        ignore_patterns: vec![
            "node_modules/".to_string(),
            "dist/".to_string(),
            "build/".to_string(),
            ".next/".to_string(),
            "coverage/".to_string(),
            "*.min.js".to_string(),
            "*.bundle.js".to_string(),
        ],
        ..Default::default()
    };

    let web_discovery = FileDiscovery::new(web_config);
    let web_files = web_discovery.discover(Path::new(path))?;

    println!("   Found {} web files", web_files.len());

    if !web_files.is_empty() {
        let mut web_by_ext: HashMap<String, usize> = HashMap::new();
        for file in &web_files {
            let ext = file
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("(none)")
                .to_string();
            *web_by_ext.entry(ext).or_default() += 1;
        }
        println!("\n   By type:");
        let mut sorted: Vec<_> = web_by_ext.iter().collect();
        sorted.sort_by(|a, b| b.1.cmp(a.1));
        for (ext, count) in sorted {
            println!("     .{}: {} files", ext, count);
        }
    }
    println!();

    // Example 4: Documentation files
    println!("4. Documentation files:");
    let docs_config = IndexingConfig {
        file_patterns: vec![
            "*.md".to_string(),
            "*.txt".to_string(),
            "*.rst".to_string(),
            "README*".to_string(),
            "CHANGELOG*".to_string(),
            "LICENSE*".to_string(),
        ],
        ignore_patterns: vec![
            "node_modules/".to_string(),
            "target/".to_string(),
            ".git/".to_string(),
        ],
        ..Default::default()
    };

    let docs_discovery = FileDiscovery::new(docs_config);
    let doc_files = docs_discovery.discover(Path::new(path))?;

    println!("   Found {} documentation files", doc_files.len());
    for file in doc_files.iter().take(10) {
        println!("     - {}", file.display());
    }
    if doc_files.len() > 10 {
        println!("     ... and {} more", doc_files.len() - 10);
    }

    println!("\n=== Example complete ===");
    Ok(())
}

