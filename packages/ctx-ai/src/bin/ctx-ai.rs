//! ctx-ai: AI/RAG CLI for ctx
//!
//! This binary provides AI-powered commands as a ctx plugin.
//!
//! # Usage
//!
//! ```bash
//! # Ask a question about the codebase
//! ctx-ai ask "How does authentication work?"
//!
//! # Debug an issue
//! ctx-ai debug "users getting 401 after login"
//!
//! # Debug with error from stdin
//! cargo build 2>&1 | ctx-ai debug --stdin
//!
//! # Analyze logs
//! ctx-ai analyze /var/log/app.log
//!
//! # Run evaluation
//! ctx-ai eval --eval-set ./eval.json
//! ```

use anyhow::Result;
use clap::{Parser, Subcommand};
use colored::Colorize;
use ctx_ai::commands::{self, AskOptions, DebugOptions, EvalOptions};
use std::io::{self, Read};
use std::path::PathBuf;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

/// AI/RAG plugin for ctx
#[derive(Parser)]
#[command(name = "ctx-ai")]
#[command(about = "AI/RAG plugin for ctx - ask questions, debug issues, analyze logs")]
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
    /// Ask a question about the codebase and get an AI-generated answer
    Ask {
        /// The question to ask about the codebase
        question: String,

        /// Index name to search (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum number of code chunks to retrieve for context
        #[arg(short, long, default_value = "10")]
        limit: usize,

        /// Enable HyDE (Hypothetical Document Embeddings) for better retrieval
        #[arg(long)]
        hyde: bool,

        /// Enable sub-question generation for complex queries
        #[arg(long)]
        expand: bool,

        /// Skip LLM reasoning and return raw search results
        #[arg(long)]
        no_reasoning: bool,

        /// Disable reranking for this query
        #[arg(long)]
        no_rerank: bool,

        /// Output as JSON
        #[arg(long)]
        json: bool,

        /// Session ID for maintaining context across multiple questions
        #[arg(long)]
        session: Option<String>,

        /// Use terse output mode for concise responses
        #[arg(long)]
        terse: bool,
    },

    /// Debug an issue by analyzing error messages or symptoms
    Debug {
        /// Description of the issue or symptom
        #[arg(required_unless_present_any = ["file", "stdin"])]
        description: Option<String>,

        /// Read error/stack trace from a file
        #[arg(short, long)]
        file: Option<PathBuf>,

        /// Read error/stack trace from stdin
        #[arg(long)]
        stdin: bool,

        /// Index name to analyze (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Output as JSON
        #[arg(long)]
        json: bool,

        /// Session ID for maintaining context across debug sessions
        #[arg(long)]
        session: Option<String>,
    },

    /// Analyze logs to identify root causes across services
    Analyze {
        /// Path to log file or directory
        #[arg(required_unless_present = "stdin")]
        path: Option<PathBuf>,

        /// Read log content from stdin
        #[arg(long)]
        stdin: bool,

        /// Comma-separated list of index names to search
        #[arg(short, long, value_delimiter = ',')]
        indexes: Option<Vec<String>>,

        /// Auto-discover and search all available indexes
        #[arg(long)]
        all_indexes: bool,

        /// Perform ephemeral analysis without indexing logs
        #[arg(long)]
        ephemeral: bool,

        /// Maximum number of code search results per collection
        #[arg(short, long, default_value = "10")]
        limit: usize,

        /// Output as JSON
        #[arg(long)]
        json: bool,
    },

    /// Evaluate RAG quality using RAGAS metrics
    Eval {
        /// Path to evaluation set JSON file
        #[arg(short, long)]
        eval_set: Option<PathBuf>,

        /// Index name to evaluate against (defaults to current directory)
        #[arg(short, long)]
        index: Option<String>,

        /// Record a new ground truth sample
        #[arg(long)]
        record: bool,

        /// Question to record (with --record)
        #[arg(long)]
        question: Option<String>,

        /// Ground truth answer (with --record)
        #[arg(long)]
        ground_truth: Option<String>,

        /// Output results as JSON
        #[arg(long)]
        json: bool,

        /// Export results in RAGAS-compatible format
        #[arg(long)]
        export: Option<PathBuf>,
    },

    /// Show or resume a debugging/analysis session
    Session {
        /// Session ID to show or resume
        session_id: String,

        /// Show session summary
        #[arg(long)]
        summary: bool,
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
        Commands::Ask {
            question,
            index,
            limit,
            hyde,
            expand,
            no_reasoning,
            no_rerank,
            json,
            session,
            terse,
        } => {
            let index_name = index.unwrap_or(default_index);
            let options = AskOptions {
                hyde,
                expand,
                no_reasoning,
                limit,
                no_rerank,
                session,
                terse,
            };

            if json {
                let answer = commands::ask_codebase(&question, &index_name, options).await?;
                println!("{}", serde_json::to_string_pretty(&answer)?);
            } else {
                // Stream the answer
                let mut stdout = io::stdout();
                let answer =
                    commands::ask_codebase_streaming(&question, &index_name, options, &mut stdout)
                        .await?;

                // Print newline after streaming
                println!();

                // Show context references
                if !answer.context.is_empty() {
                    println!("\n{}", "References:".bold());
                    for (i, ctx) in answer.context.iter().take(5).enumerate() {
                        println!(
                            "  {}. {} (lines {}-{})",
                            i + 1,
                            ctx.file_path.cyan(),
                            ctx.start_line,
                            ctx.end_line
                        );
                    }
                }
            }
        }

        Commands::Debug {
            description,
            file,
            stdin,
            index,
            json,
            session,
        } => {
            let index_name = index.unwrap_or(default_index);
            let options = DebugOptions { session };

            // Get error text from file or stdin
            let error_text = if stdin {
                let mut buffer = String::new();
                io::stdin().read_to_string(&mut buffer)?;
                Some(buffer)
            } else if let Some(ref path) = file {
                Some(std::fs::read_to_string(path)?)
            } else {
                None
            };

            let desc = description.unwrap_or_else(|| "Analyzing error".to_string());

            if json {
                let analysis = commands::debug_issue(
                    &desc,
                    error_text.as_deref(),
                    &index_name,
                    options,
                )
                .await?;
                println!("{}", serde_json::to_string_pretty(&analysis)?);
            } else {
                // Stream the analysis
                let mut stdout = io::stdout();
                let analysis = commands::debug_issue_streaming(
                    &desc,
                    error_text.as_deref(),
                    &index_name,
                    options,
                    &mut stdout,
                )
                .await?;

                println!("\n");

                // Print structured output
                println!("{}", "Summary:".bold().green());
                println!("  {}\n", analysis.summary);

                if !analysis.likely_causes.is_empty() {
                    println!("{}", "Likely Causes:".bold().yellow());
                    for (i, cause) in analysis.likely_causes.iter().enumerate() {
                        println!(
                            "  {}. {} ({:.0}% confidence)",
                            i + 1,
                            cause.description,
                            cause.confidence * 100.0
                        );
                        for evidence in &cause.evidence {
                            println!("     - {}", evidence.dimmed());
                        }
                    }
                    println!();
                }

                if !analysis.investigation_steps.is_empty() {
                    println!("{}", "Investigation Steps:".bold().blue());
                    for step in &analysis.investigation_steps {
                        println!("  {}. {}", step.step, step.action);
                    }
                    println!();
                }

                if !analysis.relevant_code.is_empty() {
                    println!("{}", "Relevant Code:".bold().magenta());
                    for code in analysis.relevant_code.iter().take(5) {
                        println!(
                            "  {} (lines {}-{})",
                            code.file_path.cyan(),
                            code.start_line,
                            code.end_line
                        );
                    }
                }
            }
        }

        Commands::Analyze {
            path,
            stdin,
            indexes,
            all_indexes,
            ephemeral,
            limit,
            json,
        } => {
            // Get log content
            let log_content = if stdin {
                let mut buffer = String::new();
                io::stdin().read_to_string(&mut buffer)?;
                buffer
            } else if let Some(ref p) = path {
                std::fs::read_to_string(p)?
            } else {
                return Err(anyhow::anyhow!("No log source specified"));
            };

            let options = commands::AnalyzeOptions {
                indexes,
                all_indexes,
                ephemeral,
                limit,
            };

            let result = commands::analyze_logs(&log_content, options).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                println!("{}", "Log Analysis:".bold().green());
                println!("  {}\n", result.summary);

                if !result.error_patterns.is_empty() {
                    println!("{}", "Error Patterns:".bold().yellow());
                    for pattern in &result.error_patterns {
                        println!("  - {}", pattern);
                    }
                    println!();
                }

                if !result.suggested_actions.is_empty() {
                    println!("{}", "Suggested Actions:".bold().blue());
                    for action in &result.suggested_actions {
                        println!("  - {}", action);
                    }
                }
            }
        }

        Commands::Eval {
            eval_set,
            index,
            record: _,
            question: _,
            ground_truth: _,
            json,
            export: _,
        } => {
            let index_name = index.unwrap_or(default_index);
            let options = EvalOptions { eval_set };

            let results = commands::evaluate_rag(&index_name, options).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&results)?);
            } else {
                println!("{}", "Evaluation Results:".bold().green());
                for result in &results {
                    println!("\n{}", "Question:".bold());
                    println!("  {}", result.sample.question);
                    println!("{}", "Metrics:".bold());
                    println!(
                        "  Context Relevance: {:.2}",
                        result.metrics.context_relevance
                    );
                    println!("  Answer Relevance: {:.2}", result.metrics.answer_relevance);
                    println!("  Faithfulness: {:.2}", result.metrics.faithfulness);
                }
            }
        }

        Commands::Session {
            session_id,
            summary,
        } => {
            if summary {
                let summary = commands::get_session_summary(&session_id).await?;
                println!("{}", summary);
            } else {
                println!("Session {} - use --summary to view details", session_id);
            }
        }
    }

    Ok(())
}
