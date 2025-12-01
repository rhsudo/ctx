use anyhow::Result;
use clap::Parser;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use indexer::cli::{Cli, Commands, ConfigAction};
use indexer::config::Config;
use indexer::indexer::{FileWatcher, IndexingPipeline, WatchEvent};
use indexer::mcp::McpServer;
use indexer::search::{format_results, SearchEngine};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    // Initialize logging
    let filter = if cli.verbose {
        EnvFilter::new("debug")
    } else {
        EnvFilter::new("info")
    };

    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_target(false))
        .init();

    // Load configuration
    let mut config = Config::load(cli.config.as_deref())?;

    match cli.command {
        Commands::Index { path, name, force } => {
            // Check if embeddings are configured
            ensure_embeddings_configured(&mut config).await?;

            let index_name = name.unwrap_or_else(|| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("default")
                    .to_string()
            });

            tracing::info!("Indexing {} as '{}'", path.display(), index_name);

            let pipeline = IndexingPipeline::new(config);
            let summary = pipeline.index(&path, &index_name, force).await?;

            println!("\n✓ Indexing complete!");
            println!("  Files processed: {}", summary.files_processed);
            println!("  Chunks created:  {}", summary.chunks_created);
            println!("  Duration:        {:.2}s", summary.duration_secs);

            if !summary.errors.is_empty() {
                println!("\n⚠ Errors ({}):", summary.errors.len());
                for error in summary.errors.iter().take(10) {
                    println!("  - {}", error);
                }
                if summary.errors.len() > 10 {
                    println!("  ... and {} more", summary.errors.len() - 10);
                }
            }
        }

        Commands::Search { query, limit, index } => {
            // Check if embeddings are configured
            ensure_embeddings_configured(&mut config).await?;

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            tracing::info!("Searching '{}' in index '{}'", query, index_name);

            let engine = SearchEngine::new(config).await?;
            let results = engine.search(&index_name, &query, limit).await?;

            if results.is_empty() {
                println!("No results found for: {}", query);
            } else {
                println!("Found {} results:\n", results.len());
                print!("{}", format_results(&results));
            }
        }

        Commands::Serve {
            stdio: _,
            sse,
            port,
            index,
        } => {
            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            let server = McpServer::new(config.clone(), index_name);

            // Determine transport (default to stdio)
            if sse {
                let port = port;
                server.serve_sse(port).await?;
            } else {
                // Default to stdio (also when --stdio is explicitly set)
                server.serve_stdio().await?;
            }
        }

        Commands::Watch {
            path,
            name,
            force,
            debounce,
        } => {
            // Check if embeddings are configured
            ensure_embeddings_configured(&mut config).await?;

            let index_name = name.unwrap_or_else(|| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("default")
                    .to_string()
            });

            // Canonicalize path for consistent matching
            let root = path.canonicalize().unwrap_or(path);

            tracing::info!("Watch mode for {} as '{}'", root.display(), index_name);

            // Perform initial indexing
            let pipeline = IndexingPipeline::new(config.clone());
            let summary = pipeline.index(&root, &index_name, force).await?;

            println!("\n✓ Initial indexing complete!");
            println!("  Files processed: {}", summary.files_processed);
            println!("  Chunks created:  {}", summary.chunks_created);
            println!("  Duration:        {:.2}s", summary.duration_secs);

            if !summary.errors.is_empty() {
                println!("\n⚠ Errors ({}):", summary.errors.len());
                for error in summary.errors.iter().take(5) {
                    println!("  - {}", error);
                }
            }

            // Set up graceful shutdown
            let running = Arc::new(AtomicBool::new(true));
            let r = running.clone();

            ctrlc::set_handler(move || {
                println!("\n\n⏹ Shutting down watcher...");
                r.store(false, Ordering::SeqCst);
            })
            .expect("Error setting Ctrl-C handler");

            // Start file watcher
            let watcher = FileWatcher::new(config.indexing.clone(), root.clone(), debounce);
            let (_debouncer, rx) = watcher.watch()?;

            println!("\n👀 Watching for changes... (Ctrl+C to stop)\n");

            // Process events
            while running.load(Ordering::SeqCst) {
                // Use recv_timeout to allow checking the running flag
                match rx.recv_timeout(std::time::Duration::from_millis(100)) {
                    Ok(event) => {
                        let result = match event {
                            WatchEvent::Modified(file_path) => {
                                println!("📝 Modified: {}", file_path.display());
                                pipeline.index_single_file(&file_path, &index_name).await
                            }
                            WatchEvent::Deleted(file_path) => {
                                println!("🗑️  Deleted: {}", file_path.display());
                                pipeline
                                    .remove_file_from_index(&file_path, &index_name)
                                    .await
                                    .map(|_| 0)
                            }
                        };

                        if let Err(e) = result {
                            eprintln!("   ⚠ Error: {}", e);
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        // Just continue to check the running flag
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                        tracing::error!("Watch channel disconnected");
                        break;
                    }
                }
            }

            println!("Watcher stopped.");
        }

        Commands::Config { action } => {
            match action {
                None => {
                    // Display current configuration
                    println!("{}", config.display()?);
                }
                Some(ConfigAction::Get { key }) => {
                    match config.get(&key) {
                        Some(value) => println!("{}", value),
                        None => {
                            eprintln!("Unknown config key: {}", key);
                            std::process::exit(1);
                        }
                    }
                }
                Some(ConfigAction::Set { key, value }) => {
                    config.set(&key, &value)?;
                    config.save()?;
                }
            }
        }
    }

    Ok(())
}

/// Ensure embeddings are configured, prompting the user if necessary
async fn ensure_embeddings_configured(config: &mut Config) -> Result<()> {
    if config.is_embeddings_configured() {
        return Ok(());
    }

    // Prompt for configuration
    config.prompt_embeddings_config()?;

    // Detect vector size
    config.detect_vector_size().await?;

    // Save configuration
    config.save()?;

    Ok(())
}
