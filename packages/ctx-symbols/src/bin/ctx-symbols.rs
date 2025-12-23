//! ctx-symbols: Symbol analysis CLI for ctx
//!
//! This binary provides symbol-related commands as a ctx plugin.
//!
//! # Usage
//!
//! ```bash
//! # Find a symbol
//! ctx-symbols find authenticate --index my-project
//!
//! # Get callers of a function
//! ctx-symbols callers process_data --depth 2
//!
//! # Get callees of a function
//! ctx-symbols callees main --depth 3
//!
//! # Find implementations of a trait
//! ctx-symbols implementations Iterator
//!
//! # Perform impact analysis
//! ctx-symbols impact authenticate --depth 3
//! ```

use anyhow::Result;
use clap::{Parser, Subcommand};
use colored::Colorize;
use ctx_symbols::{
    commands, CallGraphNode, Symbol, SymbolKind, TypeHierarchyDirection, TypeHierarchyNode,
    Visibility,
};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

/// Symbol analysis plugin for ctx
#[derive(Parser)]
#[command(name = "ctx-symbols")]
#[command(about = "Symbol analysis plugin for ctx - code intelligence and call graph analysis")]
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
    /// Find symbols by name
    #[command(alias = "symbols")]
    Find {
        /// Symbol name to search for
        name: String,

        /// Filter by symbol kind (function, method, class, struct, trait, etc.)
        #[arg(short, long)]
        kind: Option<String>,

        /// Filter by file path
        #[arg(short, long)]
        file: Option<String>,

        /// Index name (defaults to current directory name)
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum results to return
        #[arg(short, long, default_value = "20")]
        limit: usize,

        /// Output format (text, json)
        #[arg(short, long, default_value = "text")]
        output: String,
    },

    /// Find the definition of a symbol
    Definition {
        /// Symbol name
        name: String,

        /// Index name
        #[arg(short, long)]
        index: Option<String>,

        /// Output format (text, json)
        #[arg(short, long, default_value = "text")]
        output: String,
    },

    /// Find references to a symbol
    References {
        /// Symbol name
        name: String,

        /// Index name
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum results to return
        #[arg(short, long, default_value = "50")]
        limit: usize,

        /// Output format (text, json)
        #[arg(short, long, default_value = "text")]
        output: String,
    },

    /// Find functions/methods that call a symbol
    Callers {
        /// Symbol name
        name: String,

        /// Index name
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum call chain depth
        #[arg(short, long, default_value = "2")]
        depth: u32,

        /// Output format (text, json)
        #[arg(short, long, default_value = "text")]
        output: String,
    },

    /// Find functions/methods called by a symbol
    Callees {
        /// Symbol name
        name: String,

        /// Index name
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum call chain depth
        #[arg(short, long, default_value = "2")]
        depth: u32,

        /// Output format (text, json)
        #[arg(short, long, default_value = "text")]
        output: String,
    },

    /// Find implementations of a trait or interface
    Implementations {
        /// Trait or interface name
        name: String,

        /// Index name
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum results to return
        #[arg(short, long, default_value = "50")]
        limit: usize,

        /// Output format (text, json)
        #[arg(short, long, default_value = "text")]
        output: String,
    },

    /// Get type hierarchy (supertypes and subtypes)
    Hierarchy {
        /// Type name
        name: String,

        /// Index name
        #[arg(short, long)]
        index: Option<String>,

        /// Direction: supertypes, subtypes, or both
        #[arg(short, long, default_value = "both")]
        direction: String,

        /// Maximum depth
        #[arg(long, default_value = "3")]
        depth: u32,

        /// Output format (text, json)
        #[arg(short, long, default_value = "text")]
        output: String,
    },

    /// Analyze the impact of changes to a symbol
    #[command(alias = "impact-analysis")]
    Impact {
        /// Symbol name to analyze
        name: String,

        /// Index name
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum call chain depth
        #[arg(short, long, default_value = "3")]
        depth: u32,

        /// Output format (text, json)
        #[arg(short, long, default_value = "text")]
        output: String,
    },

    /// Find generic type instantiations
    Generics {
        /// Generic type (e.g., Vec, Option, Result)
        #[arg(name = "type")]
        type_name: String,

        /// Index name
        #[arg(short, long)]
        index: Option<String>,

        /// Maximum results to return
        #[arg(short, long, default_value = "50")]
        limit: usize,

        /// Output format (text, json)
        #[arg(short, long, default_value = "text")]
        output: String,
    },

    /// Show symbol statistics for an index
    Stats {
        /// Index name
        #[arg(short, long)]
        index: Option<String>,

        /// Output format (text, json)
        #[arg(short, long, default_value = "text")]
        output: String,
    },

    /// Build reverse call index for existing symbols
    #[command(name = "build-index")]
    BuildIndex {
        /// Index name
        #[arg(short, long)]
        index: Option<String>,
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
        Commands::Find {
            name,
            kind,
            file,
            index,
            limit,
            output,
        } => {
            let index_name = index.unwrap_or(default_index);
            let kind = kind.and_then(|k| SymbolKind::parse(&k));

            let results =
                commands::find_symbols(&name, kind, file.as_deref(), &index_name, limit).await?;

            if output == "json" {
                println!("{}", serde_json::to_string_pretty(&results)?);
            } else if results.is_empty() {
                println!("No symbols found matching '{}'", name);
            } else {
                println!(
                    "{} {} matching '{}':\n",
                    results.len().to_string().bold(),
                    if results.len() == 1 {
                        "symbol"
                    } else {
                        "symbols"
                    },
                    name.cyan()
                );
                for result in results {
                    print_symbol(&result.symbol, result.score);
                }
            }
        }

        Commands::Definition {
            name,
            index,
            output,
        } => {
            let index_name = index.unwrap_or(default_index);

            match commands::find_definition(&name, &index_name).await? {
                Some(symbol) => {
                    if output == "json" {
                        println!("{}", serde_json::to_string_pretty(&symbol)?);
                    } else {
                        println!("Definition of {}:\n", name.cyan().bold());
                        print_symbol(&symbol, 1.0);
                    }
                }
                None => {
                    println!("No definition found for '{}'", name);
                }
            }
        }

        Commands::References {
            name,
            index,
            limit,
            output,
        } => {
            let index_name = index.unwrap_or(default_index);

            let refs = commands::find_references(&name, &index_name, limit).await?;

            if output == "json" {
                println!("{}", serde_json::to_string_pretty(&refs)?);
            } else if refs.is_empty() {
                println!("No references found for '{}'", name);
            } else {
                println!(
                    "{} {} to '{}':\n",
                    refs.len().to_string().bold(),
                    if refs.len() == 1 {
                        "reference"
                    } else {
                        "references"
                    },
                    name.cyan()
                );
                for r in refs {
                    println!(
                        "  {} {}:{}",
                        r.name.yellow(),
                        r.file_path.dimmed(),
                        r.start_line
                    );
                }
            }
        }

        Commands::Callers {
            name,
            index,
            depth,
            output,
        } => {
            let index_name = index.unwrap_or(default_index);

            let call_graph = commands::get_callers(&name, &index_name, depth).await?;

            if output == "json" {
                println!("{}", serde_json::to_string_pretty(&call_graph)?);
            } else {
                println!("Callers of {} (depth {}):\n", name.cyan().bold(), depth);
                print_call_graph(&call_graph, 0);
            }
        }

        Commands::Callees {
            name,
            index,
            depth,
            output,
        } => {
            let index_name = index.unwrap_or(default_index);

            let call_graph = commands::get_callees(&name, &index_name, depth).await?;

            if output == "json" {
                println!("{}", serde_json::to_string_pretty(&call_graph)?);
            } else {
                println!("Callees of {} (depth {}):\n", name.cyan().bold(), depth);
                print_call_graph(&call_graph, 0);
            }
        }

        Commands::Implementations {
            name,
            index,
            limit,
            output,
        } => {
            let index_name = index.unwrap_or(default_index);

            let impls = commands::find_implementations(&name, &index_name, limit).await?;

            if output == "json" {
                println!("{}", serde_json::to_string_pretty(&impls)?);
            } else if impls.is_empty() {
                println!("No implementations found for '{}'", name);
            } else {
                println!(
                    "{} {} of '{}':\n",
                    impls.len().to_string().bold(),
                    if impls.len() == 1 {
                        "implementation"
                    } else {
                        "implementations"
                    },
                    name.cyan()
                );
                for impl_sym in impls {
                    print_symbol(&impl_sym, 1.0);
                }
            }
        }

        Commands::Hierarchy {
            name,
            index,
            direction,
            depth,
            output,
        } => {
            let index_name = index.unwrap_or(default_index);
            let dir =
                TypeHierarchyDirection::parse(&direction).unwrap_or(TypeHierarchyDirection::Both);

            let hierarchy = commands::get_type_hierarchy(&name, &index_name, dir, depth).await?;

            if output == "json" {
                println!("{}", serde_json::to_string_pretty(&hierarchy)?);
            } else {
                println!(
                    "Type hierarchy for {} ({}):\n",
                    name.cyan().bold(),
                    direction
                );
                print_type_hierarchy(&hierarchy, 0);
            }
        }

        Commands::Impact {
            name,
            index,
            depth,
            output,
        } => {
            let index_name = index.unwrap_or(default_index);

            let impact = commands::impact_analysis(&name, &index_name, depth).await?;

            if output == "json" {
                println!("{}", serde_json::to_string_pretty(&impact)?);
            } else {
                println!(
                    "Impact analysis for {} (depth {}):\n",
                    name.cyan().bold(),
                    depth
                );
                println!("  Impact score: {:.2}", impact.impact_score);
                println!(
                    "  Direct callers: {}",
                    impact.direct_callers.len().to_string().yellow()
                );
                println!(
                    "  Transitive callers: {}",
                    impact.transitive_callers.len().to_string().yellow()
                );
                println!(
                    "  Affected files: {}\n",
                    impact.affected_files.len().to_string().yellow()
                );

                if !impact.direct_callers.is_empty() {
                    println!("  {} Direct callers:", "".green());
                    for caller in &impact.direct_callers {
                        println!(
                            "    {} {}:{}",
                            caller.name.yellow(),
                            caller.file_path.dimmed(),
                            caller.line
                        );
                    }
                }

                if !impact.transitive_callers.is_empty() {
                    println!("\n  {} Transitive callers:", "".blue());
                    for caller in &impact.transitive_callers {
                        println!(
                            "    {} (depth {}) {}:{}",
                            caller.name.yellow(),
                            caller.depth,
                            caller.file_path.dimmed(),
                            caller.line
                        );
                    }
                }

                if !impact.affected_files.is_empty() {
                    println!("\n  {} Affected files:", "".magenta());
                    for file in &impact.affected_files {
                        println!("    {}", file.dimmed());
                    }
                }
            }
        }

        Commands::Generics {
            type_name,
            index,
            limit,
            output,
        } => {
            let index_name = index.unwrap_or(default_index);

            let instantiations =
                commands::find_generic_instantiations(&type_name, &index_name, limit).await?;

            if output == "json" {
                println!("{}", serde_json::to_string_pretty(&instantiations)?);
            } else if instantiations.is_empty() {
                println!("No instantiations found for '{}'", type_name);
            } else {
                println!(
                    "{} {} of '{}':\n",
                    instantiations.len().to_string().bold(),
                    if instantiations.len() == 1 {
                        "instantiation"
                    } else {
                        "instantiations"
                    },
                    type_name.cyan()
                );
                for inst in instantiations {
                    println!(
                        "  {} {}:{}",
                        inst.generic_type.yellow(),
                        inst.file_path.dimmed(),
                        inst.line
                    );
                    println!("    Args: {:?}", inst.type_arguments);
                }
            }
        }

        Commands::Stats { index, output } => {
            let index_name = index.unwrap_or(default_index);

            let stats = commands::get_stats(&index_name).await?;

            if output == "json" {
                println!("{}", serde_json::to_string_pretty(&stats)?);
            } else {
                println!("Symbol statistics for '{}':\n", index_name.cyan());
                println!(
                    "  Total symbols: {}",
                    stats.total_symbols.to_string().bold()
                );
                println!("  Functions:     {}", stats.functions);
                println!("  Methods:       {}", stats.methods);
                println!("  Classes:       {}", stats.classes);
                println!("  Structs:       {}", stats.structs);
                println!("  Traits:        {}", stats.traits);
                println!("  Other:         {}", stats.other);
            }
        }

        Commands::BuildIndex { index } => {
            let index_name = index.unwrap_or(default_index);

            println!("Building reverse call index for '{}'...", index_name.cyan());

            let updated = commands::build_reverse_index(&index_name).await?;

            println!(
                "Done! Updated {} symbols with reverse call information.",
                updated.to_string().green().bold()
            );
        }
    }

    Ok(())
}

fn print_symbol(symbol: &Symbol, score: f32) {
    let kind_str = format!("[{}]", symbol.kind.as_str());
    let visibility = if symbol.visibility == Visibility::Public {
        "pub ".green()
    } else {
        "".normal()
    };

    println!(
        "  {} {}{} {}:{}",
        kind_str.blue(),
        visibility,
        symbol.name.yellow().bold(),
        symbol.file_path.dimmed(),
        symbol.start_line
    );

    if let Some(ref sig) = symbol.signature {
        let truncated = if sig.len() > 80 {
            format!("{}...", &sig[..77])
        } else {
            sig.clone()
        };
        println!("    {}", truncated.dimmed());
    }

    if score < 1.0 {
        println!("    Score: {:.2}", score);
    }

    println!();
}

fn print_call_graph(node: &CallGraphNode, indent: usize) {
    let prefix = "  ".repeat(indent);
    let marker = if indent == 0 { "" } else { " " };

    if !node.file_path.is_empty() {
        println!(
            "{}{}{}  {}:{}",
            prefix,
            marker,
            node.name.yellow(),
            node.file_path.dimmed(),
            node.line
        );
    } else {
        println!(
            "{}{}{}  {}",
            prefix,
            marker,
            node.name.yellow(),
            "(external)".dimmed()
        );
    }

    for child in &node.children {
        print_call_graph(child, indent + 1);
    }
}

fn print_type_hierarchy(node: &TypeHierarchyNode, indent: usize) {
    let prefix = "  ".repeat(indent);

    let kind_str = node
        .kind
        .map(|k| format!("[{}] ", k.as_str()))
        .unwrap_or_default();

    let location = match (&node.file_path, node.line) {
        (Some(path), Some(line)) => format!("  {}:{}", path, line),
        _ => String::new(),
    };

    println!(
        "{}{}{}{}",
        prefix,
        kind_str.blue(),
        node.name.yellow(),
        location.dimmed()
    );

    for child in &node.children {
        print_type_hierarchy(child, indent + 1);
    }
}
