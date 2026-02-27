//! ctx-docs: Documentation CLI for ctx
//!
//! This binary provides documentation management commands as a ctx plugin.
//!
//! # Usage
//!
//! ```bash
//! # Index documentation from a URL
//! ctx-docs index https://docs.rs/tokio/latest/tokio/ --name tokio-docs
//!
//! # Search indexed documentation
//! ctx-docs search tokio-docs "spawn blocking"
//!
//! # List indexed collections
//! ctx-docs list
//!
//! # Generate a summary
//! ctx-docs summarize tokio-docs
//! ```

use anyhow::Result;
use clap::{Parser, Subcommand};
use colored::Colorize;
use ctx_docs::commands;
use ctx_docs::docgen::{GitReview, GitStatus};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

/// Documentation plugin for ctx
#[derive(Parser)]
#[command(name = "ctx-docs")]
#[command(about = "Docs plugin for ctx - documentation indexing and search")]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Enable verbose output
    #[arg(short, long, global = true)]
    verbose: bool,
}

#[derive(Subcommand)]
enum Commands {
    /// Index documentation from a URL or local path
    #[command(alias = "i")]
    Index {
        /// Source URL or local path to documentation
        source: String,

        /// Collection name for the indexed documentation
        #[arg(short, long)]
        name: String,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Search indexed documentation
    #[command(alias = "s")]
    Search {
        /// Collection name to search
        collection: String,

        /// Search query
        query: String,

        /// Maximum number of results
        #[arg(short, long, default_value = "10")]
        limit: usize,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// List indexed documentation collections
    #[command(alias = "ls")]
    List {
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Generate a summary of indexed documentation
    #[command(alias = "sum")]
    Summarize {
        /// Collection name to summarize
        collection: String,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Generate mdbook documentation from an indexed codebase
    #[command(alias = "dg")]
    Docgen {
        /// Output directory for generated documentation
        #[arg(short, long, default_value = "./docs")]
        output: String,

        /// Index name to generate documentation for (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Specific sections to generate (comma-separated: overview,api,architecture,getting-started,examples)
        #[arg(short, long, value_delimiter = ',')]
        sections: Option<Vec<String>>,

        /// Force regeneration of all sections even if they exist
        #[arg(short, long)]
        force: bool,

        /// Show plan without writing files
        #[arg(long)]
        dry_run: bool,

        /// Skip git review workflow (changes made directly)
        #[arg(long)]
        autoaccept: bool,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    // Initialize logging
    let filter = if cli.verbose {
        EnvFilter::new("debug")
    } else {
        EnvFilter::new("warn")
    };

    tracing_subscriber::registry()
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(false)
                .with_writer(std::io::stderr),
        )
        .init();

    match cli.command {
        Commands::Index { source, name, json } => {
            println!(
                "{} documentation from '{}'...",
                "Indexing".bold().green(),
                source.cyan()
            );

            let result = commands::index_docs(&source, &name).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                println!("\n{}", "Indexing Complete".bold().green());
                println!("{}", "=".repeat(50));
                println!("Collection: {}", result.collection_name.cyan());
                println!("Source: {}", result.source);
                println!(
                    "Pages indexed: {}",
                    result.pages_indexed.to_string().yellow()
                );
                println!(
                    "Chunks created: {}",
                    result.chunks_created.to_string().yellow()
                );
            }
        }

        Commands::Search {
            collection,
            query,
            limit,
            json,
        } => {
            let result = commands::search_docs(&collection, &query, limit).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                println!("{}", "Documentation Search".bold().green());
                println!("{}", "=".repeat(50));
                println!(
                    "Query: '{}' in '{}' ({} results)\n",
                    query.cyan(),
                    collection,
                    result.count
                );

                for (i, r) in result.results.iter().enumerate() {
                    println!(
                        "{}. {}",
                        (i + 1).to_string().yellow(),
                        r.title.as_deref().unwrap_or("Untitled").bold()
                    );
                    println!("   {}", r.source.dimmed());
                    println!("   Score: {:.2}", r.score);
                    let content_preview = if r.content.len() > 200 {
                        format!("{}...", &r.content[..200])
                    } else {
                        r.content.clone()
                    };
                    println!("   {}", content_preview);
                    println!();
                }
            }
        }

        Commands::List { json } => {
            let result = commands::list_docs().await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                println!("{}", "Documentation Collections".bold().green());
                println!("{}", "=".repeat(50));

                if result.collections.is_empty() {
                    println!("No collections found.");
                } else {
                    for collection in &result.collections {
                        println!("\n{}", collection.name.bold().cyan());
                        println!("  Chunks: {}", collection.page_count.to_string().yellow());
                    }
                }
            }
        }

        Commands::Docgen {
            output,
            index,
            sections,
            force,
            dry_run,
            autoaccept,
            json,
        } => {
            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            // Git review workflow (unless --autoaccept or --dry-run)
            let use_git_review = !autoaccept && !dry_run;
            let git_review = if use_git_review {
                let cwd = std::env::current_dir()?;
                match GitReview::check_status(&cwd) {
                    GitStatus::Clean => {
                        match GitReview::new(&cwd, &output) {
                            Ok(review) => {
                                review.create_preview_branch()?;
                                Some(review)
                            }
                            Err(e) => {
                                eprintln!(
                                    "{}: Git review unavailable ({}), proceeding without it",
                                    "Warning".yellow(),
                                    e
                                );
                                None
                            }
                        }
                    }
                    GitStatus::Dirty(files) => {
                        eprintln!(
                            "{}: Working directory has uncommitted changes ({} files). Commit or stash them first, or use --autoaccept.",
                            "Error".red().bold(),
                            files.len()
                        );
                        std::process::exit(1);
                    }
                    GitStatus::NotARepo => {
                        if !autoaccept {
                            eprintln!(
                                "{}: Not a git repository, proceeding without review workflow",
                                "Warning".yellow()
                            );
                        }
                        None
                    }
                }
            } else {
                None
            };

            if !json {
                println!(
                    "{} documentation for '{}' into '{}'...",
                    "Generating".bold().green(),
                    index_name.cyan(),
                    output.cyan()
                );
            }

            let result = commands::generate_docs(
                &index_name,
                &output,
                sections,
                force,
                dry_run,
                cli.verbose,
            )
            .await?;

            // Git review approval flow
            if let Some(review) = git_review {
                review.commit_changes("docgen: preview changes")?;
                let summary = review.get_change_summary()?;

                if summary.is_empty() {
                    println!("{}", "No changes generated.".yellow());
                    review.reject()?;
                } else if review.prompt_approval(&summary)? {
                    review.approve()?;
                } else {
                    review.reject()?;
                }
            } else if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                println!("\n{}", "Documentation Generation Complete".bold().green());
                println!("{}", "=".repeat(50));
                println!("Output: {}", result.output_path.cyan());
                println!(
                    "Sections generated: {}",
                    result.sections_generated.len().to_string().yellow()
                );
                for s in &result.sections_generated {
                    println!("  + {} ({} words)", s.name, s.word_count);
                }
                if !result.sections_enhanced.is_empty() {
                    println!(
                        "Sections enhanced: {}",
                        result.sections_enhanced.len().to_string().yellow()
                    );
                    for s in &result.sections_enhanced {
                        println!("  ~ {} (+{} words)", s.name, s.words_added);
                    }
                }
                println!(
                    "Total words: {}",
                    result.total_word_count.to_string().yellow()
                );
            }
        }

        Commands::Summarize { collection, json } => {
            println!(
                "{} documentation in '{}'...",
                "Summarizing".bold().green(),
                collection.cyan()
            );

            let result = commands::summarize_docs(&collection).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                println!("\n{}", "Documentation Summary".bold().green());
                println!("{}", "=".repeat(50));
                println!("Collection: {}\n", result.collection_name.cyan());
                println!("{}", result.summary.overview);

                if !result.summary.sections.is_empty() {
                    println!("\n{}", "Sections:".bold().yellow());
                    for section in &result.summary.sections {
                        println!("  - {}", section.title);
                    }
                }
            }
        }
    }

    Ok(())
}
