//! Example: AI-Powered Documentation Generation
//!
//! This example demonstrates how to:
//! 1. Analyze an indexed codebase structure
//! 2. Generate mdbook-compatible documentation
//! 3. Use the git review workflow for safe changes
//! 4. Generate specific documentation sections
//!
//! Prerequisites:
//! - Qdrant running (make qdrant-start)
//! - OpenAI API key or compatible LLM endpoint configured
//! - A codebase indexed with `indexer index`
//!
//! Run with: cargo run --example docgen_usage

use anyhow::Result;
use indexer::config::Config;
use indexer::docgen::{
    CodebaseAnalyzer, DocgenEngine, GitReview, GitStatus, MdbookProject, SectionType,
};
use indexer::search::SearchEngine;
use std::env;
use std::path::Path;
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt().with_env_filter("info").init();

    println!("=== Documentation Generation Example ===\n");

    let args: Vec<String> = env::args().collect();

    if args.len() < 2 {
        print_usage();
        return Ok(());
    }

    let config = Config::default();

    match args[1].as_str() {
        "analyze" => {
            let index_name = args.get(2).map(|s| s.as_str()).unwrap_or("indexer");
            analyze_codebase(&config, index_name).await?;
        }
        "plan" => {
            let index_name = args.get(2).map(|s| s.as_str()).unwrap_or("indexer");
            show_plan(&config, index_name).await?;
        }
        "generate" => {
            let index_name = args.get(2).map(|s| s.as_str()).unwrap_or("indexer");
            let output = args.get(3).map(|s| s.as_str()).unwrap_or("./docs");
            generate_docs(&config, index_name, output).await?;
        }
        "sections" => {
            list_section_types();
        }
        "git-status" => {
            let path = args.get(2).map(|s| s.as_str()).unwrap_or(".");
            check_git_status(path);
        }
        "mdbook" => {
            let path = args.get(2).map(|s| s.as_str()).unwrap_or("./docs");
            demo_mdbook(path).await?;
        }
        _ => {
            print_usage();
        }
    }

    println!("\n=== Example Complete ===");
    Ok(())
}

fn print_usage() {
    println!("Usage:");
    println!("  cargo run --example docgen_usage -- <command> [args]");
    println!();
    println!("Commands:");
    println!("  analyze [index]     Analyze codebase structure");
    println!("  plan [index]        Show documentation plan (dry-run)");
    println!("  generate [index] [output]  Generate documentation");
    println!("  sections            List available section types");
    println!("  git-status [path]   Check git repository status");
    println!("  mdbook [path]       Demo mdbook project creation");
    println!();
    println!("Examples:");
    println!("  # Analyze what documentation would be generated");
    println!("  cargo run --example docgen_usage -- analyze my-project");
    println!();
    println!("  # Preview documentation plan without generating");
    println!("  cargo run --example docgen_usage -- plan my-project");
    println!();
    println!("  # Generate documentation to ./docs");
    println!("  cargo run --example docgen_usage -- generate my-project ./docs");
    println!();
    println!("  # Check if git repository is ready for docgen");
    println!("  cargo run --example docgen_usage -- git-status .");
}

/// Analyze codebase structure from an index
async fn analyze_codebase(config: &Config, index_name: &str) -> Result<()> {
    println!("📊 Analyzing codebase: {}\n", index_name);

    let search_engine = Arc::new(SearchEngine::new(config.clone()).await?);
    let analyzer = CodebaseAnalyzer::new(search_engine);

    let structure = analyzer.analyze(index_name).await?;

    println!("Codebase Structure:");
    println!("  Name: {}", structure.name);
    if let Some(desc) = &structure.description {
        let preview: String = desc.lines().next().unwrap_or("").chars().take(80).collect();
        println!("  Description: {}...", preview);
    }
    println!("  Total files: {}", structure.total_files);
    println!("  Public items: {}", structure.total_public_items);
    println!();

    println!("Modules ({}):", structure.modules.len());
    for module in structure.modules.iter().take(10) {
        println!("  • {} ({})", module.name, module.path);
        if let Some(doc) = &module.doc_comment {
            let first_line = doc.lines().next().unwrap_or("");
            println!("    {}", first_line);
        }
        if !module.public_items.is_empty() {
            let items: Vec<&str> = module
                .public_items
                .iter()
                .take(5)
                .map(|i| i.name.as_str())
                .collect();
            println!("    Public: {}", items.join(", "));
        }
    }
    if structure.modules.len() > 10 {
        println!("  ... and {} more modules", structure.modules.len() - 10);
    }

    if !structure.entry_points.is_empty() {
        println!("\nEntry Points:");
        for entry in &structure.entry_points {
            println!("  • {}", entry);
        }
    }

    Ok(())
}

/// Show documentation plan without generating
async fn show_plan(config: &Config, index_name: &str) -> Result<()> {
    println!("📝 Documentation Plan for: {}\n", index_name);

    if !config.is_chat_configured() {
        println!("⚠️  Chat/LLM not configured. Add [chat] section to indexer.toml");
        println!("   Example:");
        println!("   [chat]");
        println!("   model = \"gpt-4o-mini\"");
        println!("   api_key = \"your-key\"");
        return Ok(());
    }

    let search_engine = Arc::new(SearchEngine::new(config.clone()).await?);
    let chat_config = config.chat.clone().unwrap();

    let mut engine = DocgenEngine::new(
        chat_config,
        search_engine,
        index_name.to_string(),
        true,  // verbose
        false, // force
        true,  // dry_run
    )?;

    println!("Running dry-run to generate plan...\n");

    let result = engine.generate("./docs", None).await?;

    println!("Planned Sections to Generate:");
    for section in &result.sections_generated {
        println!("  📄 {} -> {}", section.name, section.path);
    }

    println!("\nSections to Enhance:");
    for section in &result.sections_enhanced {
        println!("  ✏️  {} -> {}", section.name, section.path);
    }

    if result.sections_generated.is_empty() && result.sections_enhanced.is_empty() {
        println!("  (No sections planned - documentation may already be complete)");
    }

    Ok(())
}

/// Generate documentation with full workflow
async fn generate_docs(config: &Config, index_name: &str, output: &str) -> Result<()> {
    println!("📚 Generating documentation for: {}", index_name);
    println!("   Output: {}\n", output);

    if !config.is_chat_configured() {
        println!("⚠️  Chat/LLM not configured. Add [chat] section to indexer.toml");
        return Ok(());
    }

    // Check git status first
    let output_path = Path::new(output);
    let repo_path = output_path.parent().unwrap_or(Path::new("."));

    match GitReview::check_status(repo_path) {
        GitStatus::Clean => {
            println!("✓ Git repository is clean, ready for docgen");
        }
        GitStatus::Dirty(files) => {
            println!("⚠️  Git repository has uncommitted changes:");
            for file in files.iter().take(5) {
                println!("   - {}", file);
            }
            println!("\n   Commit or stash changes before running docgen,");
            println!("   or use --autoaccept to skip git review workflow.");
            return Ok(());
        }
        GitStatus::NotARepo => {
            println!("ℹ️  Not a git repository, changes will be applied directly");
        }
    }

    let search_engine = Arc::new(SearchEngine::new(config.clone()).await?);
    let chat_config = config.chat.clone().unwrap();

    let mut engine = DocgenEngine::new(
        chat_config,
        search_engine,
        index_name.to_string(),
        true,  // verbose
        false, // force
        false, // dry_run (actually generate)
    )?;

    println!("\n🔄 Generating documentation...\n");

    let result = engine.generate(output, None).await?;

    println!("\n✅ Documentation generated!");
    println!("   Output: {}", result.output_path);
    println!("   Sections generated: {}", result.sections_generated.len());
    println!("   Sections enhanced: {}", result.sections_enhanced.len());
    println!("   Total words: {}", result.total_word_count);

    println!("\nGenerated files:");
    for section in &result.sections_generated {
        println!("   📄 {} ({} words)", section.path, section.word_count);
    }

    for section in &result.sections_enhanced {
        println!("   ✏️  {} (+{} words)", section.path, section.words_added);
    }

    println!("\nTo build the documentation:");
    println!("   cd {} && mdbook build", output);

    Ok(())
}

/// List available section types
fn list_section_types() {
    println!("📋 Available Documentation Section Types:\n");

    let sections = SectionType::all_standard();

    for section in sections {
        println!("  • {} ({})", section.title(), section.as_str());
        match section {
            SectionType::Overview => {
                println!("    Project description, features, and use cases");
            }
            SectionType::GettingStarted => {
                println!("    Installation, configuration, and quick start guide");
            }
            SectionType::Architecture => {
                println!("    Module structure, data flow, and design patterns");
            }
            SectionType::ApiReference => {
                println!("    Public API documentation organized by module");
            }
            SectionType::Examples => {
                println!("    Usage examples extracted from code and tests");
            }
            _ => {}
        }
        println!("    File: {}", section.filename());
        println!();
    }

    println!("Custom sections can also be specified with any name.");
    println!("\nUsage with CLI:");
    println!("  indexer docgen --sections overview,getting-started,api-reference");
}

/// Check git repository status
fn check_git_status(path: &str) {
    println!("🔍 Checking git status for: {}\n", path);

    match GitReview::check_status(Path::new(path)) {
        GitStatus::Clean => {
            println!("✅ Repository is clean");
            println!("   Ready for docgen with git review workflow");
        }
        GitStatus::Dirty(files) => {
            println!("⚠️  Repository has uncommitted changes:");
            for file in &files {
                println!("   - {}", file);
            }
            println!("\nOptions:");
            println!("  1. Commit or stash your changes first");
            println!("  2. Use `indexer docgen --autoaccept` to skip git review");
        }
        GitStatus::NotARepo => {
            println!("ℹ️  Not a git repository");
            println!("   Docgen will apply changes directly (like --autoaccept)");
        }
    }
}

/// Demo mdbook project creation
async fn demo_mdbook(path: &str) -> Result<()> {
    println!("📖 Creating mdbook project at: {}\n", path);

    let mut project = MdbookProject::new(path).await?;

    if project.exists() {
        println!("ℹ️  mdbook project already exists");
        println!("   Chapters: {:?}", project.chapter_paths().keys().collect::<Vec<_>>());
        return Ok(());
    }

    project
        .create_scaffold("My Project Documentation", &["Author Name".to_string()])
        .await?;

    println!("✓ Created book.toml");
    println!("✓ Created src/SUMMARY.md");
    println!("✓ Created src/README.md");

    // Add a sample chapter
    project
        .add_chapter(
            "Getting Started",
            "getting-started.md",
            "# Getting Started\n\nWelcome to the documentation!\n\n## Installation\n\nTODO: Add installation instructions.",
        )
        .await?;

    println!("✓ Added chapter: Getting Started");

    project
        .add_chapter(
            "API Reference",
            "api-reference.md",
            "# API Reference\n\nThis section documents the public API.",
        )
        .await?;

    println!("✓ Added chapter: API Reference");

    println!("\nProject structure:");
    println!("  {}/", path);
    println!("  ├── book.toml");
    println!("  └── src/");
    println!("      ├── SUMMARY.md");
    println!("      ├── README.md");
    println!("      ├── getting-started.md");
    println!("      └── api-reference.md");

    println!("\nTo build: cd {} && mdbook build", path);
    println!("To serve: cd {} && mdbook serve", path);

    Ok(())
}
