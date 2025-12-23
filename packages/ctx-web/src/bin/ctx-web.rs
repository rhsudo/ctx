//! ctx-web: Web CLI for ctx
//!
//! This binary provides web search and research commands as a ctx plugin.
//!
//! # Usage
//!
//! ```bash
//! # Search the web
//! ctx-web search "rust async patterns"
//!
//! # Search with code context
//! ctx-web search "rust async patterns" --code --index my-project
//!
//! # Conduct deep research
//! ctx-web research "how to implement a web crawler in rust"
//! ```

use anyhow::Result;
use clap::{Parser, Subcommand};
use colored::Colorize;
use ctx_web::commands;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

/// Web plugin for ctx
#[derive(Parser)]
#[command(name = "ctx-web")]
#[command(about = "Web plugin for ctx - web search and research capabilities")]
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
    /// Search the web for information and synthesize an answer
    #[command(alias = "s")]
    Search {
        /// Search query
        query: String,

        /// Include code index for context
        #[arg(short = 'c', long)]
        code: bool,

        /// Index name for code context
        #[arg(short, long)]
        index: Option<String>,

        /// Use terse output mode (shorter answers)
        #[arg(short, long)]
        terse: bool,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Conduct deep research on a topic
    #[command(alias = "r")]
    Research {
        /// Research query or topic
        query: String,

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
        Commands::Search {
            query,
            code,
            index,
            terse,
            json,
        } => {
            let result = if terse {
                commands::web_search_terse(&query, code, index.as_deref(), terse).await?
            } else {
                commands::web_search(&query, code, index.as_deref()).await?
            };

            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                println!("{}", "Web Search Answer".bold().green());
                println!("{}", "=".repeat(50));
                println!("\n{}: {}\n", "Query".bold(), query.cyan());
                println!("{}", result.answer.answer);

                if !result.answer.web_sources.is_empty() {
                    println!("\n{}", "Web Sources:".bold().yellow());
                    for source in &result.answer.web_sources {
                        println!("  - {} ({})", source.title, source.url.dimmed());
                    }
                }

                if !result.answer.code_references.is_empty() {
                    println!("\n{}", "Code References:".bold().yellow());
                    for code_ref in &result.answer.code_references {
                        println!(
                            "  - {}:{}-{}",
                            code_ref.file_path.dimmed(),
                            code_ref.start_line,
                            code_ref.end_line
                        );
                    }
                }
            }
        }

        Commands::Research { query, json } => {
            println!(
                "{} '{}'...",
                "Researching".bold().green(),
                query.cyan()
            );

            let result = commands::research(&query).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                println!("\n{}", "Research Report".bold().green());
                println!("{}", "=".repeat(50));
                println!("\n{}: {}\n", "Topic".bold(), result.report.topic.cyan());
                println!("{}", result.report.summary);

                for section in &result.report.sections {
                    println!("\n{}", section.heading.bold().yellow());
                    println!("{}", "-".repeat(section.heading.len()));
                    println!("{}", section.content);

                    if !section.sources.is_empty() {
                        println!("\n  {}:", "Sources".dimmed());
                        for source in &section.sources {
                            println!("    - {}", source.dimmed());
                        }
                    }
                }
            }
        }
    }

    Ok(())
}
