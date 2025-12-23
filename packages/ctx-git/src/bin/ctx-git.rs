//! ctx-git: Git CLI for ctx
//!
//! This binary provides git-aware commands as a ctx plugin.
//!
//! # Usage
//!
//! ```bash
//! # Analyze a diff range
//! ctx-git diff-analyze HEAD~5..HEAD
//!
//! # Search blame for commits
//! ctx-git blame-search "fix authentication"
//!
//! # Analyze change impact of a file
//! ctx-git change-impact src/auth.rs
//! ```

use anyhow::Result;
use clap::{Parser, Subcommand};
use colored::Colorize;
use ctx_git::commands;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

/// Git plugin for ctx
#[derive(Parser)]
#[command(name = "ctx-git")]
#[command(about = "Git plugin for ctx - diff analysis, blame search, and change impact")]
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
    /// Analyze git diff and find affected code in the index
    #[command(alias = "diff")]
    DiffAnalyze {
        /// Git range to analyze (e.g., HEAD~5..HEAD, main..feature)
        range: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Only show changed files without code impact analysis
        #[arg(long)]
        files_only: bool,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Search git blame for commits matching a query
    #[command(alias = "search")]
    BlameSearch {
        /// Search query (matches commit message, author, or SHA)
        query: String,

        /// Files to search (defaults to all tracked files)
        #[arg(short, long)]
        files: Option<Vec<String>>,

        /// Index name to correlate with code (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum number of results to return
        #[arg(short, long, default_value = "20")]
        limit: usize,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Analyze the impact of changes to a file on the codebase
    #[command(alias = "impact")]
    ChangeImpact {
        /// File path to analyze (relative to repository root)
        file: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Include transitive callers in analysis
        #[arg(long)]
        transitive: bool,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Get blame information for a file
    Blame {
        /// File path to get blame for
        file: String,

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

    // Get default index name from current directory
    let default_index = std::env::current_dir()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_else(|| "default".to_string());

    match cli.command {
        Commands::DiffAnalyze {
            range,
            index,
            files_only,
            json,
        } => {
            let index_name = index.unwrap_or(default_index);

            if files_only {
                let diff = commands::analyze_diff_files_only(&range)?;

                if json {
                    println!("{}", serde_json::to_string_pretty(&diff)?);
                } else {
                    println!(
                        "{} analyzing {}",
                        "Diff".bold().green(),
                        range.cyan()
                    );
                    println!(
                        "  {} files changed ({} additions, {} deletions)\n",
                        diff.changed_files.len(),
                        format!("+{}", diff.total_additions).green(),
                        format!("-{}", diff.total_deletions).red()
                    );

                    for file in &diff.changed_files {
                        let change_marker = match file.change_type {
                            ctx_git::ChangeType::Added => "+".green(),
                            ctx_git::ChangeType::Deleted => "-".red(),
                            ctx_git::ChangeType::Modified => "M".yellow(),
                            ctx_git::ChangeType::Renamed => "R".blue(),
                            ctx_git::ChangeType::Copied => "C".blue(),
                        };
                        println!(
                            "  {} {} ({} +{}, -{})",
                            change_marker,
                            file.path,
                            format!("{:?}", file.change_type).dimmed(),
                            file.additions.to_string().green(),
                            file.deletions.to_string().red()
                        );
                    }
                }
            } else {
                let result = commands::analyze_diff(&range, &index_name).await?;

                if json {
                    println!("{}", serde_json::to_string_pretty(&result)?);
                } else {
                    println!(
                        "{} analyzing {}",
                        "Diff".bold().green(),
                        range.cyan()
                    );
                    println!(
                        "  {} files changed ({} additions, {} deletions)\n",
                        result.diff.changed_files.len(),
                        format!("+{}", result.diff.total_additions).green(),
                        format!("-{}", result.diff.total_deletions).red()
                    );

                    for file in &result.diff.changed_files {
                        let change_marker = match file.change_type {
                            ctx_git::ChangeType::Added => "+".green(),
                            ctx_git::ChangeType::Deleted => "-".red(),
                            ctx_git::ChangeType::Modified => "M".yellow(),
                            ctx_git::ChangeType::Renamed => "R".blue(),
                            ctx_git::ChangeType::Copied => "C".blue(),
                        };
                        println!(
                            "  {} {} ({} +{}, -{})",
                            change_marker,
                            file.path,
                            format!("{:?}", file.change_type).dimmed(),
                            file.additions.to_string().green(),
                            file.deletions.to_string().red()
                        );
                    }

                    if let Some(impact) = &result.impact {
                        println!("\n{}", "Impact Analysis:".bold().yellow());
                        println!(
                            "  Risk Level: {}",
                            match impact.risk_level {
                                ctx_git::RiskLevel::Low => "Low".green(),
                                ctx_git::RiskLevel::Medium => "Medium".yellow(),
                                ctx_git::RiskLevel::High => "High".red(),
                                ctx_git::RiskLevel::Critical => "Critical".red().bold(),
                            }
                        );
                        println!(
                            "  Overall Impact Score: {:.2}",
                            impact.overall_impact_score
                        );
                        println!(
                            "  Total Affected Files: {}",
                            impact.total_affected_files
                        );

                        if !impact.recommendations.is_empty() {
                            println!("\n  {}:", "Recommendations".bold());
                            for rec in &impact.recommendations {
                                println!("    {}", rec);
                            }
                        }
                    }
                }
            }
        }

        Commands::BlameSearch {
            query,
            files,
            index: _,
            limit,
            json,
        } => {
            let results = commands::search_blame(&query, files, limit)?;

            if json {
                println!("{}", serde_json::to_string_pretty(&results)?);
            } else if results.is_empty() {
                println!("No blame entries found matching '{}'", query);
            } else {
                println!(
                    "{} {} matching '{}':\n",
                    results.len().to_string().bold(),
                    if results.len() == 1 { "result" } else { "results" },
                    query.cyan()
                );

                for result in &results {
                    println!(
                        "  {} {}:{}-{}",
                        result.entry.short_sha.yellow(),
                        result.file.dimmed(),
                        result.entry.start_line,
                        result.entry.end_line
                    );
                    println!(
                        "    {} <{}>",
                        result.entry.author.green(),
                        result.entry.email.dimmed()
                    );
                    println!("    {}", result.entry.message);
                    println!();
                }
            }
        }

        Commands::ChangeImpact {
            file,
            index,
            transitive,
            json,
        } => {
            let index_name = index.unwrap_or(default_index);
            let result = commands::analyze_change_impact(&file, &index_name, transitive).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                println!(
                    "{} for {}:\n",
                    "Change Impact".bold().green(),
                    file.cyan()
                );

                let impact = &result.file_impact;
                println!("  Impact Score: {:.2}", impact.impact_score);
                println!(
                    "  Symbols Defined: {}",
                    impact.symbols.len().to_string().yellow()
                );
                println!(
                    "  Direct Callers: {}",
                    impact.direct_caller_count.to_string().yellow()
                );
                println!(
                    "  Transitive Callers: {}",
                    impact.transitive_caller_count.to_string().yellow()
                );
                println!(
                    "  Dependent Files: {}\n",
                    impact.dependent_files.len().to_string().yellow()
                );

                if !impact.symbols.is_empty() {
                    println!("  {}:", "Symbols".bold());
                    for symbol in impact.symbols.iter().take(10) {
                        println!("    - {}", symbol);
                    }
                    if impact.symbols.len() > 10 {
                        println!("    ... and {} more", impact.symbols.len() - 10);
                    }
                    println!();
                }

                if !impact.dependent_files.is_empty() {
                    println!("  {}:", "Dependent Files".bold());
                    for dep in impact.dependent_files.iter().take(10) {
                        println!("    - {}", dep.dimmed());
                    }
                    if impact.dependent_files.len() > 10 {
                        println!(
                            "    ... and {} more",
                            impact.dependent_files.len() - 10
                        );
                    }
                }

                if let Some(callers) = &result.transitive_callers {
                    println!("\n  {}:", "Transitive Callers".bold());
                    for caller in callers.iter().take(20) {
                        println!(
                            "    [depth {}] {} {}:{}",
                            caller.depth,
                            caller.name.yellow(),
                            caller.file_path.dimmed(),
                            caller.line
                        );
                    }
                    if callers.len() > 20 {
                        println!("    ... and {} more", callers.len() - 20);
                    }
                }
            }
        }

        Commands::Blame { file, json } => {
            let blame = commands::get_blame(&file)?;

            if json {
                println!("{}", serde_json::to_string_pretty(&blame)?);
            } else {
                println!("{} for {}:\n", "Blame".bold().green(), file.cyan());

                for entry in &blame.entries {
                    println!(
                        "  {} {} (lines {}-{})",
                        entry.short_sha.yellow(),
                        entry.author.green(),
                        entry.start_line,
                        entry.end_line
                    );
                    println!("    {}", entry.message.dimmed());
                }
            }
        }
    }

    Ok(())
}
