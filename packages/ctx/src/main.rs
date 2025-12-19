use anyhow::Result;
use clap::Parser;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use ctx::cli::{Cli, Commands, ConfigAction, DocsAction, PipelineType, SessionAction};
use ctx::config::{home_config_path, Config, InitOptions};
use ctx::debug::DebugEngine;
use ctx::docs::{
    format_docs_results, DocsCrawler, DocsIndexingPipeline, DocsSearchEngine, DocsSummarizer,
};
use ctx::eval::{EvalSample, EvalSet, RagasEvaluator};
use ctx::indexer::{FileWatcher, IndexingPipeline, SwiftidePipeline, WatchEvent};
use ctx::logs::LogAnalysisEngine;
use ctx::mcp::McpServer;
use ctx::search::{format_results, ReasoningPipeline, SearchEngine};
use ctx::symbols::{SymbolIndex, SymbolKind, SymbolQuery};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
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
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(false)
                .with_writer(std::io::stderr),
        )
        .init();

    // Load configuration
    let mut config = Config::load(cli.config.as_deref())?;

    // Validate rerank configuration if enabled (log warning if endpoint may be unreachable)
    validate_rerank_config(&config);

    match cli.command {
        Commands::Index {
            path,
            name,
            force,
            pipeline,
            capture_images,
        } => {
            // Check if embeddings are configured
            ensure_embeddings_configured(&mut config).await?;

            // Apply capture_images flag to PDF config
            if capture_images {
                config.pdf.capture_images = true;
            }

            let index_name = name.unwrap_or_else(|| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("default")
                    .to_string()
            });

            let pipeline_name = match pipeline {
                PipelineType::Swiftide => "swiftide (streaming)",
                PipelineType::Primitive => "primitive (line-based)",
            };
            tracing::info!(
                "Indexing {} as '{}' using {} pipeline",
                path.display(),
                index_name,
                pipeline_name
            );

            let summary = match pipeline {
                PipelineType::Swiftide => {
                    let swiftide = SwiftidePipeline::new(config);
                    swiftide.index(&path, &index_name, force).await?
                }
                PipelineType::Primitive => {
                    let primitive = IndexingPipeline::new(config);
                    primitive.index(&path, &index_name, force).await?
                }
            };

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

        Commands::Search {
            query,
            limit,
            index,
            fastembed,
            hybrid,
            no_rerank,
            content_types,
            exclude_content_types,
            languages,
            file_patterns,
            exclude_patterns,
            synthesize,
            terse: _terse,
            group_by_file,
            json,
        } => {
            // Check if embeddings are configured (unless using fastembed override)
            if !fastembed {
                ensure_embeddings_configured(&mut config).await?;
            }

            // Enable hybrid search in config if flag is set
            if hybrid {
                config.query.hybrid_search = true;
            }

            // Disable reranking if --no-rerank flag is set
            if no_rerank {
                config.embedding.rerank.enabled = false;
            }

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            let search_mode = if hybrid { " (hybrid)" } else { "" };
            tracing::info!(
                "Searching '{}' in index '{}'{}",
                query,
                index_name,
                search_mode
            );

            let engine = if fastembed {
                SearchEngine::new_with_fastembed_override(config.clone()).await?
            } else {
                SearchEngine::new(config.clone()).await?
            };

            // Build search filter from CLI options
            let filter = ctx::search::SearchFilter {
                content_types,
                exclude_content_types,
                languages,
                file_patterns,
                exclude_patterns,
            };

            let context = ctx::search::QueryContext::for_code_search();

            let results = if hybrid && config.probe.enabled {
                // Use hybrid search combining semantic + lexical via probe
                let root_path = std::env::current_dir()?;
                let hybrid_engine =
                    ctx::search::HybridSearch::with_rrf_k(&root_path, config.probe.rrf_k);

                if hybrid_engine.is_lexical_available() {
                    hybrid_engine
                        .hybrid_search(&engine, &index_name, &query, limit, &context, &filter)
                        .await?
                } else {
                    tracing::warn!("Hybrid search requested but probe binary not found. Using semantic-only search.");
                    engine
                        .search_with_filters(&index_name, &query, limit, &context, &filter)
                        .await?
                }
            } else {
                engine
                    .search_with_filters(&index_name, &query, limit, &context, &filter)
                    .await?
            };

            // Generate file groups if requested
            let file_groups = if group_by_file {
                Some(ctx::search::group_results_by_file(&results))
            } else {
                None
            };

            // Handle synthesis: streaming for terminal, JSON for --json flag
            if synthesize && !json {
                // Streaming mode: output directly to terminal and skip results
                if let Some(ref chat_config) = config.chat {
                    match ctx::search::ResultSynthesizer::new(chat_config) {
                        Ok(synthesizer) => {
                            if let Err(e) = synthesizer
                                .synthesize_streaming(&query, None, &results)
                                .await
                            {
                                tracing::warn!("Synthesis failed: {}", e);
                            }
                        }
                        Err(e) => {
                            tracing::warn!("Failed to create synthesizer: {}", e);
                        }
                    }
                } else {
                    eprintln!("Warning: --synthesize requires [chat] configuration.");
                }
                return Ok(());
            }

            // Generate synthesis for JSON output
            let synthesis = if synthesize && json {
                if let Some(ref chat_config) = config.chat {
                    match ctx::search::ResultSynthesizer::new(chat_config) {
                        Ok(synthesizer) => {
                            match synthesizer.synthesize(&query, None, &results).await {
                                Ok(s) => Some(s),
                                Err(e) => {
                                    tracing::warn!("Synthesis failed: {}", e);
                                    None
                                }
                            }
                        }
                        Err(e) => {
                            tracing::warn!("Failed to create synthesizer: {}", e);
                            None
                        }
                    }
                } else {
                    eprintln!(
                        "Warning: --synthesize requires [chat] configuration. Skipping synthesis."
                    );
                    None
                }
            } else {
                None
            };

            if json {
                let mut output = serde_json::json!({
                    "query": query,
                    "index": index_name,
                    "count": results.len(),
                    "results": results,
                });

                if let Some(groups) = &file_groups {
                    output["file_groups"] = serde_json::json!(groups);
                }

                if let Some(synth) = &synthesis {
                    output["synthesis"] = serde_json::json!(synth);
                }

                println!("{}", serde_json::to_string_pretty(&output)?);
            } else if results.is_empty() {
                println!("No results found for: {}", query);
            } else {
                // Print file groups if requested
                if let Some(groups) = &file_groups {
                    println!("📁 File Groups ({} files)\n", groups.len());
                    for group in groups {
                        println!(
                            "  {} ({} chunks, lines {}-{})",
                            group.file_path,
                            group.chunk_count,
                            group.line_range.0,
                            group.line_range.1
                        );
                        if !group.symbols_found.is_empty() {
                            println!("    Symbols: {}", group.symbols_found.join(", "));
                        }
                    }
                    println!();
                }

                println!("Found {} results:\n", results.len());
                print!("{}", format_results(&results));
            }
        }

        Commands::Serve {
            stdio: _,
            sse,
            host,
            port,
            index,
            root,
        } => {
            // Canonicalize root path if provided, otherwise use current directory
            let root_path = match root {
                Some(p) => Some(p.canonicalize().unwrap_or(p)),
                None => std::env::current_dir().ok(),
            };

            // index is Option<String> - when None, server will search all indexes
            let server = McpServer::new(config.clone(), index, root_path);

            // Determine transport (default to stdio)
            if sse {
                server.serve_sse(&host, port).await?;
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
            pipeline,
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

            let pipeline_name = match pipeline {
                PipelineType::Swiftide => "swiftide (streaming)",
                PipelineType::Primitive => "primitive (line-based)",
            };
            tracing::info!(
                "Watch mode for {} as '{}' using {} pipeline",
                root.display(),
                index_name,
                pipeline_name
            );

            // Perform initial indexing and set up pipeline for watch events
            // Note: Watch mode uses the primitive pipeline for incremental updates
            // as it has better support for single-file re-indexing
            let primitive_pipeline = IndexingPipeline::new(config.clone());

            let summary = match pipeline {
                PipelineType::Swiftide => {
                    let swiftide = SwiftidePipeline::new(config.clone());
                    swiftide.index(&root, &index_name, force).await?
                }
                PipelineType::Primitive => {
                    primitive_pipeline.index(&root, &index_name, force).await?
                }
            };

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

            // Process events using the primitive pipeline for incremental updates
            while running.load(Ordering::SeqCst) {
                // Use recv_timeout to allow checking the running flag
                match rx.recv_timeout(std::time::Duration::from_millis(100)) {
                    Ok(event) => {
                        let result = match event {
                            WatchEvent::Modified(file_path) => {
                                println!("📝 Modified: {}", file_path.display());
                                primitive_pipeline
                                    .index_single_file(&file_path, &index_name)
                                    .await
                            }
                            WatchEvent::Deleted(file_path) => {
                                println!("🗑️  Deleted: {}", file_path.display());
                                primitive_pipeline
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
                Some(ConfigAction::Get { key }) => match config.get(&key) {
                    Some(value) => println!("{}", value),
                    None => {
                        eprintln!("Unknown config key: {}", key);
                        std::process::exit(1);
                    }
                },
                Some(ConfigAction::Set { key, value }) => {
                    config.set(&key, &value)?;
                    config.save()?;
                }
            }
        }

        Commands::Init {
            embedding_api_base,
            embedding_model,
            embedding_api_key,
            qdrant_url,
            qdrant_collection_prefix,
            chat_api_base,
            chat_model,
            chat_api_key,
            quiet,
            output,
        } => {
            // Determine output path (default to ~/.ctx.toml)
            let output_path = output
                .unwrap_or_else(|| home_config_path().unwrap_or_else(|| PathBuf::from("ctx.toml")));

            println!("🚀 Initializing ctx configuration\n");
            println!("   Config will be saved to: {}\n", output_path.display());

            // Start with defaults or existing config at output path
            let mut config = if output_path.exists() {
                Config::load(Some(&output_path)).unwrap_or_default()
            } else {
                Config::default()
            };

            // Build init options from CLI args
            let options = InitOptions {
                embedding_api_base,
                embedding_model,
                embedding_api_key,
                qdrant_url,
                qdrant_collection_prefix,
                chat_api_base,
                chat_model,
                chat_api_key,
            };

            // Apply CLI and env var overrides
            config.apply_init_options(&options);

            // Always prompt for embeddings config in interactive mode
            // (CLI args already applied above, prompt lets user confirm/change)
            if !quiet {
                config.prompt_embeddings_config()?;
            } else if !config.is_embeddings_configured() {
                anyhow::bail!(
                    "Embedding configuration required. Provide --embedding-api-base or set INDEXER_EMBEDDING_API_BASE environment variable."
                );
            }

            // Detect vector size from the embedding API
            config.detect_vector_size().await?;

            // Prompt for qdrant config if not in quiet mode
            if !quiet {
                config.prompt_qdrant_config()?;
            }

            // Prompt for chat config if not in quiet mode
            if !quiet {
                config.prompt_chat_config()?;
            }

            // Save to output path
            config.save_to(output_path)?;

            println!("\n✓ Configuration initialized successfully!");
        }

        Commands::ListPlugins => {
            let plugins = ctx_core::plugin::discover_command_plugins();
            let mcp_plugins = ctx_core::plugin::discover_mcp_plugins();

            if plugins.is_empty() && mcp_plugins.is_empty() {
                println!("No plugins discovered in PATH");
            } else {
                if !plugins.is_empty() {
                    println!("Command Plugins:");
                    for plugin in &plugins {
                        println!("  • ctx-{} ({})", plugin.name, plugin.path.display());
                    }
                }

                if !mcp_plugins.is_empty() {
                    if !plugins.is_empty() {
                        println!();
                    }
                    println!("MCP Server Plugins:");
                    for plugin in &mcp_plugins {
                        println!("  • ctx-{}-mcp ({})", plugin.name, plugin.path.display());
                    }
                }
            }
        }

        Commands::Eval {
            eval_set,
            index,
            record,
            question,
            ground_truth,
            json,
            export,
            fastembed,
        } => {
            // Check if chat is configured
            if !config.is_chat_configured() {
                anyhow::bail!(
                    "Eval command requires chat configuration. Run `ctx init` or add [chat] section to config."
                );
            }

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            let chat_config = config.chat.clone().unwrap();

            if record {
                // Record a new ground truth sample
                let q = question.ok_or_else(|| {
                    anyhow::anyhow!("--question is required when recording a sample")
                })?;

                let search_engine = Arc::new(if fastembed {
                    SearchEngine::new_with_fastembed_override(config.clone()).await?
                } else {
                    SearchEngine::new(config.clone()).await?
                });

                // Search for context
                let results = search_engine.search(&index_name, &q, 10).await?;
                let context: Vec<String> = results
                    .iter()
                    .map(|r| {
                        format!(
                            "{}:{}-{}\n{}",
                            r.file_path, r.start_line, r.end_line, r.content
                        )
                    })
                    .collect();

                let sample = EvalSample {
                    question: q,
                    ground_truth,
                    context,
                    answer: None,
                };

                // Add to eval set or create new one
                let eval_path =
                    eval_set.unwrap_or_else(|| std::path::PathBuf::from("eval_set.json"));
                let mut set = if eval_path.exists() {
                    EvalSet::load(&eval_path)?
                } else {
                    EvalSet::new(&index_name)
                };

                set.add_sample(sample);
                set.save(&eval_path)?;
                println!("✓ Sample recorded to {}", eval_path.display());
            } else {
                // Run evaluation
                let eval_path = eval_set
                    .ok_or_else(|| anyhow::anyhow!("--eval-set is required to run evaluation"))?;

                if !eval_path.exists() {
                    anyhow::bail!("Evaluation set not found: {}", eval_path.display());
                }

                let set = EvalSet::load(&eval_path)?;
                let evaluator = RagasEvaluator::new(&chat_config)?;

                if !json {
                    eprintln!(
                        "📊 Evaluating {} samples from '{}'...\n",
                        set.samples.len(),
                        set.name
                    );
                }

                // Run evaluation with answer generation
                let search_engine = Arc::new(if fastembed {
                    SearchEngine::new_with_fastembed_override(config.clone()).await?
                } else {
                    SearchEngine::new(config.clone()).await?
                });

                let reasoning_pipeline = ReasoningPipeline::new(
                    chat_config.clone(),
                    config.reasoning.clone(),
                    search_engine,
                    index_name,
                )?;

                // Generate answers for samples that don't have them
                let mut samples_with_answers: Vec<EvalSample> = Vec::new();
                for sample in &set.samples {
                    let mut s = sample.clone();
                    if s.answer.is_none() {
                        let answer = reasoning_pipeline
                            .reason(&s.question, false, false, 10)
                            .await?;
                        s.answer = Some(answer.answer);
                        s.context = answer
                            .context
                            .iter()
                            .map(|r| format!("{}:{}\n{}", r.file_path, r.start_line, r.content))
                            .collect();
                    }
                    samples_with_answers.push(s);
                }

                let (results, aggregate) = evaluator
                    .evaluate_batch(&samples_with_answers)
                    .await
                    .map(|results| {
                        let n = results.len() as f64;
                        let aggregate = ctx::eval::EvalMetrics {
                            context_relevance: results
                                .iter()
                                .map(|r| r.metrics.context_relevance)
                                .sum::<f64>()
                                / n,
                            faithfulness: results
                                .iter()
                                .map(|r| r.metrics.faithfulness)
                                .sum::<f64>()
                                / n,
                            answer_relevance: results
                                .iter()
                                .map(|r| r.metrics.answer_relevance)
                                .sum::<f64>()
                                / n,
                            overall: results.iter().map(|r| r.metrics.overall).sum::<f64>() / n,
                        };
                        (results, aggregate)
                    })?;

                if let Some(export_path) = export {
                    let ragas_json = RagasEvaluator::export_ragas_json(&results)?;
                    std::fs::write(&export_path, ragas_json)?;
                    println!("✓ Results exported to {}", export_path.display());
                }

                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "results": results,
                            "aggregate": aggregate
                        }))?
                    );
                } else {
                    print_eval_results(&results, &aggregate);
                }
            }
        }

        Commands::Ask {
            question,
            index,
            limit,
            hyde,
            expand,
            no_reasoning,
            no_rerank,
            json,
            fastembed,
            session: _session,
            terse: _terse,
        } => {
            // Disable reranking if --no-rerank flag is set
            if no_rerank {
                config.embedding.rerank.enabled = false;
            }

            // Check if chat is configured (required for reasoning)
            if !no_reasoning && !config.is_chat_configured() {
                anyhow::bail!(
                    "Ask command requires chat configuration. Run `ctx init` or add [chat] section to config, or use --no-reasoning for raw search."
                );
            }

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            if !json {
                eprintln!("🔍 Searching index '{}' for: {}\n", index_name, question);
            }

            let search_engine = Arc::new(if fastembed {
                SearchEngine::new_with_fastembed_override(config.clone()).await?
            } else {
                SearchEngine::new(config.clone()).await?
            });

            if no_reasoning {
                // Raw search mode
                let results = search_engine.search(&index_name, &question, limit).await?;

                if json {
                    println!("{}", serde_json::to_string_pretty(&results)?);
                } else if results.is_empty() {
                    println!("No results found for: {}", question);
                } else {
                    println!("Found {} results:\n", results.len());
                    print!("{}", format_results(&results));
                }
            } else {
                // Use reasoning pipeline
                let chat_config = config.chat.clone().unwrap();
                let reasoning_config = config.reasoning.clone();

                // Override settings from CLI flags
                let use_hyde = hyde || config.query.advanced.hyde;
                let use_expand = expand || config.query.advanced.subquestions;

                let pipeline = ReasoningPipeline::new(
                    chat_config,
                    reasoning_config,
                    search_engine,
                    index_name,
                )?;

                if json {
                    let answer = pipeline
                        .reason(&question, use_hyde, use_expand, limit)
                        .await?;
                    println!("{}", serde_json::to_string_pretty(&answer)?);
                } else {
                    // Stream the answer to stdout
                    eprintln!("{}", "═".repeat(60));
                    eprintln!(" Answer ");
                    eprintln!("{}\n", "═".repeat(60));

                    let mut stdout = std::io::stdout();
                    let answer = pipeline
                        .reason_streaming(&question, use_hyde, use_expand, limit, &mut stdout)
                        .await?;

                    // Print context after streaming completes
                    println!("\n");
                    print_reasoning_context(&answer);
                }
            }
        }

        Commands::Debug {
            description,
            file,
            stdin,
            index,
            json,
            fastembed,
            session: _session,
        } => {
            // Check if chat is configured
            if !config.is_chat_configured() {
                anyhow::bail!(
                    "Debug command requires chat configuration. Run `ctx init` or add [chat] section to config."
                );
            }

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            // Collect error text from file or stdin
            let error_text = if stdin {
                let mut buffer = String::new();
                io::stdin().read_to_string(&mut buffer)?;
                Some(buffer)
            } else if let Some(file_path) = file {
                Some(std::fs::read_to_string(&file_path)?)
            } else {
                None
            };

            // Get description, defaulting to error text if not provided
            let desc = description
                .or_else(|| error_text.clone())
                .unwrap_or_else(|| "Unknown issue".to_string());

            if !json {
                eprintln!("🔍 Analyzing issue in index '{}'...\n", index_name);
            }

            let search_engine = Arc::new(if fastembed {
                SearchEngine::new_with_fastembed_override(config.clone()).await?
            } else {
                SearchEngine::new(config.clone()).await?
            });
            let debug_engine =
                DebugEngine::new(config.chat.clone().unwrap(), search_engine, index_name)?;

            if json {
                let analysis = debug_engine.analyze(&desc, error_text.as_deref()).await?;
                println!("{}", serde_json::to_string_pretty(&analysis)?);
            } else {
                // Stream the analysis to stdout
                eprintln!("{}", "═".repeat(60));
                eprintln!(" Debug Analysis ");
                eprintln!("{}\n", "═".repeat(60));

                let mut stdout = std::io::stdout();
                let analysis = debug_engine
                    .analyze_streaming(&desc, error_text.as_deref(), &mut stdout)
                    .await?;

                // Print structured summary after streaming
                println!("\n");
                print_debug_summary(&analysis);
            }
        }

        Commands::Analyze {
            path,
            stdin,
            indexes,
            all_indexes,
            ephemeral: _, // TODO: implement ephemeral mode
            limit: _,
            json,
            fastembed,
        } => {
            // Check if chat is configured
            if !config.is_chat_configured() {
                anyhow::bail!(
                    "Analyze command requires chat configuration. Run `ctx init` or add [chat] section to config."
                );
            }

            // Determine which indexes to search
            let search_engine = Arc::new(if fastembed {
                SearchEngine::new_with_fastembed_override(config.clone()).await?
            } else {
                SearchEngine::new(config.clone()).await?
            });
            let index_names = if all_indexes {
                search_engine.discover_indexes().await?
            } else if let Some(idx_list) = indexes {
                idx_list
            } else {
                // Default to current directory index
                vec![std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())]
            };

            if index_names.is_empty() {
                anyhow::bail!("No indexes found. Use --indexes to specify indexes or --all-indexes to auto-discover.");
            }

            if !json {
                eprintln!(
                    "🔍 Analyzing logs against indexes: {}\n",
                    index_names.join(", ")
                );
            }

            let engine =
                LogAnalysisEngine::new(config.chat.clone().unwrap(), search_engine, index_names)?;

            if json {
                let analysis = if stdin {
                    let mut buffer = String::new();
                    io::stdin().read_to_string(&mut buffer)?;
                    engine.analyze_content(&buffer, "stdin").await?
                } else if let Some(log_path) = path {
                    engine.analyze_path(&log_path).await?
                } else {
                    anyhow::bail!("Either --stdin or a path must be provided");
                };
                println!("{}", serde_json::to_string_pretty(&analysis)?);
            } else {
                // Stream the analysis to stdout
                eprintln!("{}", "═".repeat(60));
                eprintln!(" Log Analysis ");
                eprintln!("{}\n", "═".repeat(60));

                let mut stdout = std::io::stdout();
                let analysis = if stdin {
                    let mut buffer = String::new();
                    io::stdin().read_to_string(&mut buffer)?;
                    engine
                        .analyze_content_streaming(&buffer, "stdin", &mut stdout)
                        .await?
                } else if let Some(log_path) = path {
                    engine
                        .analyze_path_streaming(&log_path, &mut stdout)
                        .await?
                } else {
                    anyhow::bail!("Either --stdin or a path must be provided");
                };

                // Print structured summary after streaming
                println!("\n");
                print_log_summary(&analysis);
            }
        }

        Commands::WebSearch {
            query,
            index,
            output,
            session: _session,
            terse: _terse,
            json,
        } => {
            // Check if chat is configured
            if !config.is_chat_configured() {
                anyhow::bail!(
                    "WebSearch command requires chat configuration. Run `ctx init` or add [chat] section to config."
                );
            }

            // Check web services health
            let web_engine = ctx::web::WebSearchEngine::new(config.clone())?;
            let (searxng_ok, crawl4ai_ok) = web_engine.health_check().await?;

            if !searxng_ok {
                anyhow::bail!(
                    "SearXNG is not available at {}. Make sure it's running.",
                    config.web.searxng_url
                );
            }

            if !crawl4ai_ok {
                tracing::warn!(
                    "Crawl4AI is not available at {}. Will fall back to search snippets.",
                    config.web.crawl4ai_url
                );
            }

            let include_code = index.is_some();
            let index_name = index.as_deref();
            let streaming_enabled = config.web.search.streaming && !json;

            if !json {
                eprintln!("🔍 Searching the web for: {}\n", query);
            }

            // Create search engine if we need to include code index
            let web_engine = if include_code {
                let search_engine = Arc::new(SearchEngine::new(config.clone()).await?);
                ctx::web::WebSearchEngine::with_search_engine(config.clone(), search_engine)?
            } else {
                ctx::web::WebSearchEngine::new(config.clone())?
            };

            // Progress callback for verbose feedback
            let progress_cb: Option<ctx::web::ProgressCallback> = if !json {
                Some(Box::new(|msg: &str| {
                    eprintln!("{}", msg);
                }))
            } else {
                None
            };

            // Choose streaming or non-streaming path
            let answer = if streaming_enabled {
                // Streaming path - print answer header first
                eprintln!("\n{}", "═".repeat(60));
                eprintln!(" Answer (streaming) ");
                eprintln!("{}\n", "═".repeat(60));

                let mut stdout = std::io::stdout();
                web_engine
                    .search_streaming(
                        &query,
                        include_code,
                        index_name,
                        progress_cb.as_ref(),
                        &mut stdout,
                    )
                    .await?
            } else {
                // Non-streaming path with progress callbacks
                web_engine
                    .search_with_progress(&query, include_code, index_name, progress_cb.as_ref())
                    .await?
            };

            if json {
                println!("{}", serde_json::to_string_pretty(&answer)?);
            } else if !streaming_enabled {
                print_web_search_answer(&answer);
            } else {
                // Streaming already printed the answer, just show sources
                println!("\n");
                print_web_search_sources(&answer);
            }

            // Write to output file if specified
            if let Some(output_path) = output {
                let content = if json {
                    serde_json::to_string_pretty(&answer)?
                } else {
                    format_web_search_markdown(&answer, &query)
                };
                std::fs::write(&output_path, content)?;
                eprintln!("\n✓ Results saved to {}", output_path.display());
            }
        }

        Commands::Research {
            topic,
            index,
            output,
            persist: _,
            max_queries,
            max_iterations,
            session: _session,
            terse: _terse,
            json,
        } => {
            // Apply CLI overrides for research limits
            if let Some(mq) = max_queries {
                config.web.research.max_queries = mq;
            }
            if let Some(mi) = max_iterations {
                config.web.research.max_iterations = mi;
            }

            // Check if chat is configured
            if !config.is_chat_configured() {
                anyhow::bail!(
                    "Research command requires chat configuration. Run `ctx init` or add [chat] section to config."
                );
            }

            // Check web services health
            let temp_engine = ctx::web::WebSearchEngine::new(config.clone())?;
            let (searxng_ok, crawl4ai_ok) = temp_engine.health_check().await?;

            if !searxng_ok {
                anyhow::bail!(
                    "SearXNG is not available at {}. Make sure it's running.",
                    config.web.searxng_url
                );
            }

            if !crawl4ai_ok {
                tracing::warn!(
                    "Crawl4AI is not available at {}. Will fall back to search snippets.",
                    config.web.crawl4ai_url
                );
            }

            let include_code = index.is_some();
            let index_name = index.as_deref();

            if !json {
                eprintln!("🔬 Researching: {}\n", topic);
            }

            // Create research engine
            let research_engine = if include_code {
                let search_engine = Arc::new(SearchEngine::new(config.clone()).await?);
                ctx::web::ResearchEngine::with_search_engine(config.clone(), search_engine)?
            } else {
                ctx::web::ResearchEngine::new(config.clone())?
            };

            let manager = research_engine.create_session_manager();

            // Stream to console when not outputting JSON
            let stream = !json;
            let report = research_engine
                .research(&topic, include_code, index_name, &manager, stream)
                .await?;

            if !json {
                eprintln!("\n{}", manager.format_tasks());
            }

            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print_research_report(&report);
            }

            // Write to output file if specified
            if let Some(output_path) = output {
                let content = if json {
                    serde_json::to_string_pretty(&report)?
                } else {
                    format_research_markdown(&report)
                };
                std::fs::write(&output_path, content)?;
                eprintln!("\n✓ Research report saved to {}", output_path.display());
            }
        }

        Commands::Docs { action } => {
            match action {
                DocsAction::Index {
                    source,
                    name,
                    force,
                    max_pages,
                    output,
                    json,
                } => {
                    ensure_embeddings_configured(&mut config).await?;

                    let is_url = DocsCrawler::is_url(&source);
                    let collection_name = name.unwrap_or_else(|| {
                        if is_url {
                            extract_domain_name(&source)
                        } else {
                            Path::new(&source)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("docs")
                                .to_string()
                        }
                    });

                    if !json {
                        let mode = if is_url { "URL" } else { "local" };
                        eprintln!("📚 Indexing documentation ({} mode): {}", mode, source);
                        eprintln!("   Collection: {}\n", collection_name);
                    }

                    // Create crawler with appropriate settings
                    let mut docs_config = config.docs.clone();
                    if let Some(max) = max_pages {
                        docs_config.max_pages = max;
                    }

                    let crawler = if is_url {
                        DocsCrawler::new(
                            docs_config,
                            &config.web.crawl4ai_url,
                            config.web.crawl_timeout_secs,
                        )?
                    } else {
                        DocsCrawler::new_local_only(docs_config)?
                    };

                    // Progress callback
                    let progress_json = json;
                    let progress_callback: Option<ctx::docs::ProgressCallback> = if !json {
                        Some(Box::new(move |progress: &ctx::docs::CrawlProgress| {
                            if !progress_json {
                                eprint!(
                                    "\r   Progress: {}/{} ({} failed) - {}",
                                    progress.completed,
                                    progress.total,
                                    progress.failed,
                                    progress
                                        .current
                                        .as_deref()
                                        .unwrap_or("...")
                                        .chars()
                                        .take(50)
                                        .collect::<String>()
                                );
                            }
                        }))
                    } else {
                        None
                    };

                    // Crawl documentation
                    let pages = if is_url {
                        crawler
                            .crawl_url(
                                &source,
                                &collection_name,
                                config.web.max_concurrent_crawls,
                                progress_callback,
                            )
                            .await?
                    } else {
                        crawler
                            .crawl_local(Path::new(&source), &collection_name, progress_callback)
                            .await?
                    };

                    if !json {
                        eprintln!("\n\n   Crawled {} pages, indexing...", pages.len());
                    }

                    // Index the pages
                    let pipeline = DocsIndexingPipeline::new(config.clone());
                    let summary = pipeline.index(pages, &collection_name, force).await?;

                    if json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&serde_json::json!({
                                "collection": collection_name,
                                "pages_processed": summary.pages_processed,
                                "chunks_created": summary.chunks_created,
                                "duration_secs": summary.duration_secs,
                                "errors": summary.errors
                            }))?
                        );
                    } else {
                        println!("\n✓ Documentation indexed!");
                        println!("  Collection:      {}", collection_name);
                        println!("  Pages processed: {}", summary.pages_processed);
                        println!("  Chunks created:  {}", summary.chunks_created);
                        println!("  Duration:        {:.2}s", summary.duration_secs);

                        if !summary.errors.is_empty() {
                            println!("\n⚠ Errors ({}):", summary.errors.len());
                            for error in summary.errors.iter().take(5) {
                                println!("  - {}", error);
                            }
                            if summary.errors.len() > 5 {
                                println!("  ... and {} more", summary.errors.len() - 5);
                            }
                        }
                    }

                    // Generate summary if requested
                    if let Some(output_path) = output {
                        if config.is_chat_configured() {
                            if !json {
                                eprintln!("\n📝 Generating summary...");
                            }
                            let summarizer = DocsSummarizer::new(config.clone()).await?;
                            let summary = summarizer.summarize(&collection_name).await?;

                            let content = summary.to_markdown();
                            std::fs::write(&output_path, content)?;

                            if !json {
                                eprintln!("✓ Summary saved to {}", output_path.display());
                            }
                        } else {
                            eprintln!(
                                "⚠ Summary generation requires chat configuration. Skipping."
                            );
                        }
                    }
                }

                DocsAction::Search {
                    query,
                    limit,
                    collection,
                    no_rerank,
                    json,
                } => {
                    ensure_embeddings_configured(&mut config).await?;

                    // Disable reranking if --no-rerank flag is set
                    if no_rerank {
                        config.embedding.rerank.enabled = false;
                    }

                    let search_engine = DocsSearchEngine::new(config.clone()).await?;

                    let results = if let Some(ref coll) = collection {
                        if !json {
                            eprintln!("🔍 Searching '{}' in collection '{}'...\n", query, coll);
                        }
                        search_engine.search(coll, &query, limit).await?
                    } else {
                        if !json {
                            eprintln!("🔍 Searching '{}' across all documentation...\n", query);
                        }
                        search_engine.search_all(&query, limit).await?
                    };

                    if json {
                        println!("{}", serde_json::to_string_pretty(&results)?);
                    } else if results.is_empty() {
                        println!("No results found for: {}", query);
                    } else {
                        println!("Found {} results:\n", results.len());
                        print!("{}", format_docs_results(&results));
                    }
                }

                DocsAction::List { json } => {
                    ensure_embeddings_configured(&mut config).await?;

                    let search_engine = DocsSearchEngine::new(config.clone()).await?;
                    let collections = search_engine.list_collections().await?;

                    if json {
                        println!("{}", serde_json::to_string_pretty(&collections)?);
                    } else if collections.is_empty() {
                        println!("No documentation collections found.");
                        println!("\nUse 'ctx docs index <source>' to index documentation.");
                    } else {
                        println!("Documentation Collections:\n");
                        for coll in &collections {
                            println!("  • {}", coll.display_name);
                        }
                        println!("\nTotal: {} collection(s)", collections.len());
                    }
                }

                DocsAction::Summarize {
                    collection,
                    output,
                    json,
                } => {
                    if !config.is_chat_configured() {
                        anyhow::bail!(
                            "Summarize command requires chat configuration. Run `ctx init` or add [chat] section to config."
                        );
                    }

                    let summarizer = DocsSummarizer::new(config.clone()).await?;

                    if json {
                        let summary = summarizer.summarize(&collection).await?;
                        println!("{}", serde_json::to_string_pretty(&summary)?);

                        if let Some(output_path) = output {
                            let content = summary.to_markdown();
                            std::fs::write(&output_path, content)?;
                        }
                    } else {
                        eprintln!("{}", "═".repeat(60));
                        eprintln!(" Documentation Summary: {} ", collection);
                        eprintln!("{}\n", "═".repeat(60));

                        let mut stdout = std::io::stdout();
                        let summary = summarizer
                            .summarize_streaming(&collection, &mut stdout)
                            .await?;

                        // Print summary metadata after streaming
                        println!("\n");
                        print_docs_summary_meta(&summary);

                        if let Some(output_path) = output {
                            let content = summary.to_markdown();
                            std::fs::write(&output_path, content)?;
                            eprintln!("\n✓ Summary saved to {}", output_path.display());
                        }
                    }
                }
            }
        }

        Commands::Docgen {
            output,
            index,
            sections,
            dry_run,
            force,
            verbose,
            autoaccept,
        } => {
            use ctx::docgen::{DocgenEngine, GitReview, GitStatus};

            if !config.is_chat_configured() {
                anyhow::bail!(
                    "Docgen command requires chat configuration. Run `ctx init` or add [chat] section to config."
                );
            }

            ensure_embeddings_configured(&mut config).await?;

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            let output_path = output.to_string_lossy().to_string();
            let current_dir = std::env::current_dir()?;

            // Determine if we should use git review workflow
            let use_git_review = !autoaccept && !dry_run;
            let git_review = if use_git_review {
                match GitReview::check_status(&current_dir) {
                    GitStatus::Clean => match GitReview::new(&current_dir, &output_path) {
                        Ok(gr) => {
                            if verbose {
                                eprintln!(
                                    "📌 Using git review workflow on branch '{}'",
                                    gr.original_branch_name()
                                );
                            }
                            Some(gr)
                        }
                        Err(e) => {
                            eprintln!("⚠ Could not initialize git review: {}. Proceeding with direct changes.", e);
                            None
                        }
                    },
                    GitStatus::Dirty(files) => {
                        anyhow::bail!(
                            "Working directory has uncommitted changes:\n  {}\n\nCommit or stash changes first, or use --autoaccept to skip git review.",
                            files.iter().take(5).cloned().collect::<Vec<_>>().join("\n  ")
                        );
                    }
                    GitStatus::NotARepo => {
                        if verbose {
                            eprintln!("📌 Not a git repository. Proceeding with direct changes.");
                        }
                        None
                    }
                }
            } else {
                None
            };

            // Create preview branch if using git review
            if let Some(ref gr) = git_review {
                gr.create_preview_branch()?;
                if verbose {
                    eprintln!("📌 Created preview branch: {}", gr.preview_branch_name());
                }
            }

            eprintln!("📚 Generating documentation for index '{}'\n", index_name);

            let search_engine = Arc::new(SearchEngine::new(config.clone()).await?);
            let chat_config = config.chat.clone().unwrap();

            let mut engine = DocgenEngine::new(
                chat_config,
                search_engine,
                index_name,
                verbose,
                force,
                dry_run,
            )?;

            let result = match engine.generate(&output_path, sections).await {
                Ok(r) => r,
                Err(e) => {
                    // On error, cleanup git state
                    if let Some(ref gr) = git_review {
                        let _ = gr.reject();
                    }
                    return Err(e);
                }
            };

            if dry_run {
                println!("\n📋 Dry run - Documentation plan:");
                println!("   Output directory: {}", result.output_path);
                println!(
                    "   Sections to generate: {}",
                    result.sections_generated.len()
                );
                for section in &result.sections_generated {
                    println!("     • {} ({})", section.name, section.path);
                }
                println!("   Sections to enhance: {}", result.sections_enhanced.len());
                for section in &result.sections_enhanced {
                    println!("     • {} ({})", section.name, section.path);
                }
            } else if let Some(ref gr) = git_review {
                // Commit changes and run approval flow
                gr.commit_changes("docgen: preview generated documentation")?;

                let summary = gr.get_change_summary()?;

                if summary.is_empty() {
                    println!("\n📝 No documentation changes generated.");
                    gr.reject()?;
                } else {
                    let approved = gr.prompt_approval(&summary)?;

                    if approved {
                        gr.approve()?;
                    } else {
                        gr.reject()?;
                    }
                }
            } else {
                // Direct mode (autoaccept or non-git)
                println!("\n✓ Documentation generated!");
                println!("  Output directory: {}", result.output_path);
                println!("  Sections generated: {}", result.sections_generated.len());
                println!("  Sections enhanced: {}", result.sections_enhanced.len());
                println!("  Total words: {}", result.total_word_count);
            }
        }

        Commands::Symbols {
            name,
            index,
            kind,
            file,
            definitions_only,
            references_only,
            limit,
            json,
        } => {
            ensure_embeddings_configured(&mut config).await?;

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            // Check if symbol index exists before proceeding
            if !check_symbol_index(&config, &index_name, json).await? {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "error": "symbol_index_not_found",
                            "message": "Symbol index not found. Re-index with: ctx index <path> --force"
                        }))?
                    );
                }
                return Ok(());
            }

            if !json {
                eprintln!(
                    "🔍 Searching for symbol '{}' in index '{}'...\n",
                    name, index_name
                );
            }

            let symbol_index = SymbolIndex::new(config.clone(), &index_name).await?;

            // Build the query
            let mut query = SymbolQuery::new().name(&name);

            if let Some(kind_str) = kind {
                if let Some(symbol_kind) = parse_symbol_kind(&kind_str) {
                    query = query.kind(symbol_kind);
                } else {
                    anyhow::bail!(
                        "Invalid symbol kind '{}'. Valid kinds: function, method, class, struct, trait, interface, type, constant, variable, module",
                        kind_str
                    );
                }
            }

            if let Some(file_path) = file {
                query = query.file(&file_path);
            }

            if definitions_only {
                query = query.definitions_only();
            }

            if references_only {
                query = query.references_only();
            }

            query = query.limit(limit);

            let results = symbol_index.search(&query).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&results)?);
            } else if results.is_empty() {
                println!("No symbols found matching '{}'", name);
            } else {
                println!("Found {} symbol(s):\n", results.len());
                print_symbol_results(&results);
            }
        }

        Commands::Callers {
            name,
            index,
            depth,
            json,
        } => {
            ensure_embeddings_configured(&mut config).await?;

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            // Check if symbol index exists before proceeding
            if !check_symbol_index(&config, &index_name, json).await? {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "error": "symbol_index_not_found",
                            "message": "Symbol index not found. Re-index with: ctx index <path> --force"
                        }))?
                    );
                }
                return Ok(());
            }

            if !json {
                eprintln!("🔍 Finding callers of '{}' (depth: {})...\n", name, depth);
            }

            let store = ctx::symbols::SymbolStore::new(config.clone(), &index_name).await?;
            let call_graph = store.get_callers(&name, depth).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&call_graph)?);
            } else {
                print_call_graph(&call_graph, ctx::symbols::CallDirection::Callers);
            }
        }

        Commands::Callees {
            name,
            index,
            depth,
            json,
        } => {
            ensure_embeddings_configured(&mut config).await?;

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            // Check if symbol index exists before proceeding
            if !check_symbol_index(&config, &index_name, json).await? {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "error": "symbol_index_not_found",
                            "message": "Symbol index not found. Re-index with: ctx index <path> --force"
                        }))?
                    );
                }
                return Ok(());
            }

            if !json {
                eprintln!("🔍 Finding callees of '{}' (depth: {})...\n", name, depth);
            }

            let store = ctx::symbols::SymbolStore::new(config.clone(), &index_name).await?;
            let call_graph = store.get_callees(&name, depth).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&call_graph)?);
            } else {
                print_call_graph(&call_graph, ctx::symbols::CallDirection::Callees);
            }
        }

        Commands::References {
            name,
            index,
            limit,
            json,
        } => {
            ensure_embeddings_configured(&mut config).await?;

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            // Check if symbol index exists before proceeding
            if !check_symbol_index(&config, &index_name, json).await? {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "error": "symbol_index_not_found",
                            "message": "Symbol index not found. Re-index with: ctx index <path> --force"
                        }))?
                    );
                }
                return Ok(());
            }

            if !json {
                eprintln!("🔍 Finding references to '{}'...\n", name);
            }

            let store = ctx::symbols::SymbolStore::new(config.clone(), &index_name).await?;
            let references = store.find_references_to(&name, limit).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&references)?);
            } else if references.is_empty() {
                println!("No references found for '{}'", name);
            } else {
                print_references(&references, &name);
            }
        }

        Commands::Definition { name, index, json } => {
            ensure_embeddings_configured(&mut config).await?;

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            // Check if symbol index exists before proceeding
            if !check_symbol_index(&config, &index_name, json).await? {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "error": "symbol_index_not_found",
                            "message": "Symbol index not found. Re-index with: ctx index <path> --force"
                        }))?
                    );
                }
                return Ok(());
            }

            if !json {
                eprintln!("🔍 Finding definition of '{}'...\n", name);
            }

            let store = ctx::symbols::SymbolStore::new(config.clone(), &index_name).await?;
            let definition = store.find_definition(&name).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&definition)?);
            } else if let Some(def) = definition {
                print_definition(&def);
            } else {
                println!("No definition found for '{}'", name);
            }
        }

        Commands::Implementations {
            name,
            index,
            limit,
            json,
        } => {
            ensure_embeddings_configured(&mut config).await?;

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            // Check if symbol index exists before proceeding
            if !check_symbol_index(&config, &index_name, json).await? {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "error": "symbol_index_not_found",
                            "message": "Symbol index not found. Re-index with: ctx index <path> --force"
                        }))?
                    );
                }
                return Ok(());
            }

            if !json {
                eprintln!("🔍 Finding implementations of '{}'...\n", name);
            }

            let store = ctx::symbols::SymbolStore::new(config.clone(), &index_name).await?;
            let implementations = store.find_implementations(&name, limit).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&implementations)?);
            } else if implementations.is_empty() {
                println!("No implementations found for '{}'", name);
            } else {
                print_implementations(&implementations, &name);
            }
        }

        Commands::ImpactAnalysis {
            name,
            index,
            depth,
            json,
        } => {
            ensure_embeddings_configured(&mut config).await?;

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            // Check if symbol index exists before proceeding
            if !check_symbol_index(&config, &index_name, json).await? {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "error": "symbol_index_not_found",
                            "message": "Symbol index not found. Re-index with: ctx index <path> --force"
                        }))?
                    );
                }
                return Ok(());
            }

            if !json {
                eprintln!(
                    "🔍 Analyzing impact of changes to '{}' (depth: {})...\n",
                    name, depth
                );
            }

            let store = ctx::symbols::SymbolStore::new(config.clone(), &index_name).await?;
            let impact = store.impact_analysis(&name, depth).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&impact)?);
            } else {
                print_impact_analysis(&impact);
            }
        }

        Commands::DiffAnalyze {
            range,
            index,
            files_only,
            json,
        } => {
            use ctx::git::GitRepo;

            let current_dir = std::env::current_dir()?;

            if !GitRepo::is_git_repo(&current_dir) {
                anyhow::bail!(
                    "Not a git repository. Run this command from within a git repository."
                );
            }

            let repo = GitRepo::open(&current_dir)?;
            let (base_ref, head_ref) = GitRepo::parse_range(&range)?;

            if !json {
                eprintln!("🔍 Analyzing diff {}..{}\n", base_ref, head_ref);
            }

            let diff = repo.diff_analyze(&base_ref, &head_ref)?;

            if files_only {
                if json {
                    println!("{}", serde_json::to_string_pretty(&diff)?);
                } else {
                    print_diff_analysis(&diff);
                }
            } else {
                // Include code impact analysis
                ensure_embeddings_configured(&mut config).await?;

                let index_name = index.unwrap_or_else(|| {
                    std::env::current_dir()
                        .ok()
                        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                        .unwrap_or_else(|| "default".to_string())
                });

                let impact = ctx::git::analyze_diff_impact(&config, &index_name, &diff).await?;

                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "diff": diff,
                            "impact": impact
                        }))?
                    );
                } else {
                    print_diff_analysis(&diff);
                    println!();
                    print_file_impact_analysis(&impact);
                }
            }
        }

        Commands::BlameSearch {
            query,
            files,
            index,
            limit,
            json,
        } => {
            use ctx::git::GitRepo;

            let current_dir = std::env::current_dir()?;

            if !GitRepo::is_git_repo(&current_dir) {
                anyhow::bail!(
                    "Not a git repository. Run this command from within a git repository."
                );
            }

            let repo = GitRepo::open(&current_dir)?;

            // Get files to search
            let search_files = if let Some(file_patterns) = files {
                file_patterns
            } else {
                // Default to all tracked files
                repo.tracked_files().unwrap_or_default()
            };

            if !json {
                eprintln!(
                    "🔍 Searching blame for '{}' in {} files...\n",
                    query,
                    search_files.len()
                );
            }

            let results = repo.blame_search_files(&search_files, &query)?;
            let results: Vec<_> = results.into_iter().take(limit).collect();

            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &results
                            .iter()
                            .map(|(file, entry)| {
                                serde_json::json!({
                                    "file": file,
                                    "commit": entry.commit_sha,
                                    "short_sha": entry.short_sha,
                                    "author": entry.author,
                                    "message": entry.message,
                                    "lines": format!("{}-{}", entry.start_line, entry.end_line),
                                    "timestamp": entry.timestamp
                                })
                            })
                            .collect::<Vec<_>>()
                    )?
                );
            } else {
                print_blame_search_results(&results, &query);
            }

            // Optionally correlate with code index
            if index.is_some() {
                use colored::Colorize;
                ensure_embeddings_configured(&mut config).await?;
                let index_name = index.unwrap();
                if !json {
                    eprintln!(
                        "\n🔗 Searching for related code in index '{}'...\n",
                        index_name
                    );
                }
                let search_engine = SearchEngine::new(config.clone()).await?;
                let code_results = search_engine.search(&index_name, &query, 5).await?;
                if !code_results.is_empty() && !json {
                    println!("\n{}", "Related Code:".bold());
                    for result in &code_results {
                        println!(
                            "  📄 {}:{}-{}",
                            result.file_path, result.start_line, result.end_line
                        );
                    }
                }
            }
        }

        Commands::ChangeImpact {
            file,
            index,
            transitive: _,
            json,
        } => {
            use ctx::git::GitRepo;

            let current_dir = std::env::current_dir()?;

            if !GitRepo::is_git_repo(&current_dir) {
                anyhow::bail!(
                    "Not a git repository. Run this command from within a git repository."
                );
            }

            ensure_embeddings_configured(&mut config).await?;

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            // Normalize file path to match index format (./path/to/file)
            let normalized_path = if file.starts_with("./") {
                file.clone()
            } else if file.starts_with('/') {
                // Absolute path - make relative to current dir
                let current_dir = std::env::current_dir()?;
                match std::path::Path::new(&file).strip_prefix(&current_dir) {
                    Ok(rel) => format!("./{}", rel.display()),
                    Err(_) => file.clone(),
                }
            } else {
                format!("./{}", file)
            };

            if !json {
                eprintln!(
                    "🔍 Analyzing impact of changes to '{}'...\n",
                    normalized_path
                );
            }

            let impact =
                ctx::git::analyze_file_impact(&config, &index_name, &normalized_path).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&impact)?);
            } else {
                print_file_impact(&impact);
            }
        }

        Commands::Types {
            pattern,
            index,
            limit,
            json,
        } => {
            ensure_embeddings_configured(&mut config).await?;

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            if !json {
                eprintln!(
                    "🔍 Searching for type implementations matching '{}'...\n",
                    pattern
                );
            }

            let store = ctx::symbols::SymbolStore::new(config.clone(), &index_name).await?;
            let results = store.find_type_implementations(&pattern, limit).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&results)?);
            } else if results.is_empty() {
                println!("No type implementations found matching '{}'", pattern);
            } else {
                print_type_implementations(&results, &pattern);
            }
        }

        Commands::Hierarchy {
            name,
            index,
            subtypes,
            supertypes,
            depth,
            json,
        } => {
            ensure_embeddings_configured(&mut config).await?;

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            let direction = if subtypes && supertypes {
                ctx::symbols::TypeHierarchyDirection::Both
            } else if subtypes {
                ctx::symbols::TypeHierarchyDirection::Subtypes
            } else if supertypes {
                ctx::symbols::TypeHierarchyDirection::Supertypes
            } else {
                ctx::symbols::TypeHierarchyDirection::Both
            };

            if !json {
                eprintln!(
                    "🔍 Analyzing type hierarchy for '{}' ({}, depth: {})...\n",
                    name,
                    direction.as_str(),
                    depth
                );
            }

            let store = ctx::symbols::SymbolStore::new(config.clone(), &index_name).await?;
            let hierarchy = store.get_type_hierarchy(&name, direction, depth).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&hierarchy)?);
            } else {
                print_type_hierarchy(&hierarchy);
            }
        }

        Commands::Generics {
            name,
            index,
            limit,
            json,
        } => {
            ensure_embeddings_configured(&mut config).await?;

            let index_name = index.unwrap_or_else(|| {
                std::env::current_dir()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_else(|| "default".to_string())
            });

            if !json {
                eprintln!("🔍 Finding instantiations of generic type '{}'...\n", name);
            }

            let store = ctx::symbols::SymbolStore::new(config.clone(), &index_name).await?;
            let instantiations = store.find_generic_instantiations(&name, limit).await?;

            if json {
                println!("{}", serde_json::to_string_pretty(&instantiations)?);
            } else if instantiations.is_empty() {
                println!("No instantiations found for generic type '{}'", name);
            } else {
                print_generic_instantiations(&instantiations, &name);
            }
        }

        Commands::Session { action } => {
            use ctx::mcp::{SessionAction as MpcSessionAction, SessionManager};

            // Create session manager with optional file persistence for CLI
            let session_manager = if let Some(ref persistence_dir) = config.sessions.persistence_dir
            {
                SessionManager::with_persistence(
                    config.sessions.ttl_minutes,
                    config.sessions.max_history,
                    persistence_dir,
                )
            } else {
                // Default to ~/.ctx/sessions for CLI if not configured
                let default_dir = std::env::var("HOME")
                    .ok()
                    .map(|h| format!("{}/.ctx/sessions", h));

                if let Some(dir) = default_dir {
                    SessionManager::with_persistence(
                        config.sessions.ttl_minutes,
                        config.sessions.max_history,
                        &dir,
                    )
                } else {
                    SessionManager::new(config.sessions.ttl_minutes, config.sessions.max_history)
                }
            };

            match action {
                SessionAction::List { json: json_output } => {
                    let sessions = session_manager.list_sessions();
                    if json_output {
                        println!("{}", serde_json::to_string_pretty(&sessions)?);
                    } else if sessions.is_empty() {
                        println!("No active sessions.");
                    } else {
                        println!("Active Sessions:\n");
                        for summary in sessions {
                            println!(
                                "  {} - {} searches, {} files",
                                summary.id, summary.search_count, summary.files_count
                            );
                        }
                    }
                }
                SessionAction::Show {
                    id,
                    json: json_output,
                } => {
                    if let Some(session) = session_manager.get(&id) {
                        if json_output {
                            println!("{}", serde_json::to_string_pretty(&session)?);
                        } else {
                            println!("Session: {}\n", session.id);
                            if let Some(problem) = &session.problem_statement {
                                println!("Problem: {}\n", problem);
                            }
                            if !session.search_history.is_empty() {
                                println!("Search History:");
                                for entry in &session.search_history {
                                    println!(
                                        "  - {} ({} results)",
                                        entry.query, entry.result_count
                                    );
                                }
                            }
                            if !session.key_insights.is_empty() {
                                println!("\nKey Insights:");
                                for insight in &session.key_insights {
                                    println!("  • {}", insight);
                                }
                            }
                        }
                    } else {
                        anyhow::bail!("Session '{}' not found", id);
                    }
                }
                SessionAction::Clear { id } => {
                    if session_manager.clear(&id) {
                        println!("Session '{}' cleared.", id);
                    } else {
                        anyhow::bail!("Session '{}' not found", id);
                    }
                }
                SessionAction::Create {
                    problem,
                    id,
                    hypothesis,
                } => {
                    let session_id = id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                    let session = session_manager.get_or_create(&session_id);
                    session_manager.update(&session.id, MpcSessionAction::SetProblem(problem));
                    if let Some(h) = hypothesis {
                        session_manager.update(&session.id, MpcSessionAction::SetHypothesis(h));
                    }
                    println!("Session '{}' created.", session.id);
                }
                SessionAction::Insight { id, insight } => {
                    if session_manager.get(&id).is_some() {
                        session_manager.update(&id, MpcSessionAction::AddInsight(insight.clone()));
                        println!("Added insight to session '{}'.", id);
                    } else {
                        anyhow::bail!("Session '{}' not found", id);
                    }
                }
            }
        }
    }

    Ok(())
}

/// Print debug analysis summary without the main text (for streaming mode)
fn print_debug_summary(analysis: &ctx::debug::DebugAnalysis) {
    use colored::Colorize;

    // Parsed error info
    println!("\n{}", "Error Type".bold().underline());
    println!("{:?}", analysis.parsed_error.error_type);

    if let Some(ref code) = analysis.parsed_error.error_code {
        println!("{}: {}", "Error Code".bold(), code);
    }

    // Likely causes
    if !analysis.likely_causes.is_empty() {
        println!("\n{}", "Likely Causes".bold().underline());
        for (i, cause) in analysis.likely_causes.iter().enumerate() {
            let confidence_color = if cause.confidence > 0.7 {
                "green"
            } else if cause.confidence > 0.4 {
                "yellow"
            } else {
                "red"
            };
            let confidence_str = format!("{:.0}%", cause.confidence * 100.0);
            println!(
                "{}. {} {}",
                i + 1,
                cause.description,
                format!("[{}]", confidence_str).color(confidence_color)
            );
            for evidence in &cause.evidence {
                println!("   • {}", evidence.dimmed());
            }
        }
    }

    // Relevant code
    if !analysis.relevant_code.is_empty() {
        println!("\n{}", "Relevant Code".bold().underline());
        for (i, code_ref) in analysis.relevant_code.iter().take(5).enumerate() {
            println!(
                "{}. {}:{}-{}",
                i + 1,
                code_ref.file_path.cyan(),
                code_ref.start_line,
                code_ref.end_line
            );
        }
        if analysis.relevant_code.len() > 5 {
            println!("   ... and {} more", analysis.relevant_code.len() - 5);
        }
    }

    // Investigation steps
    if !analysis.investigation_steps.is_empty() {
        println!("\n{}", "Investigation Steps".bold().underline());
        for step in &analysis.investigation_steps {
            println!("{}. {}", step.step, step.action);
            if !step.rationale.is_empty() {
                println!("   {}", step.rationale.dimmed());
            }
        }
    }

    // Related files
    if !analysis.related_files.is_empty() {
        println!("\n{}", "Related Files".bold().underline());
        for file in &analysis.related_files {
            println!("• {}", file);
        }
    }
}

/// Print log analysis summary info after streaming (without the analysis text)
fn print_log_summary(analysis: &ctx::logs::LogAnalysis) {
    use colored::Colorize;

    // Timeline
    if !analysis.timeline.is_empty() {
        println!("{}", "Timeline".bold().underline());
        for event in analysis.timeline.iter().take(15) {
            let ts_str = event
                .timestamp
                .map(|ts| ts.format("%H:%M:%S%.3f").to_string())
                .unwrap_or_else(|| "??:??:??".to_string());

            let level_color = match event.level {
                ctx::logs::LogLevel::Error | ctx::logs::LogLevel::Fatal => "red",
                ctx::logs::LogLevel::Warn => "yellow",
                _ => "white",
            };

            let service_str = event
                .service
                .as_ref()
                .map(|s| format!("[{}] ", s))
                .unwrap_or_default();
            println!(
                "{} {}{}: {}",
                ts_str.dimmed(),
                service_str.cyan(),
                format!("{}", event.level).color(level_color),
                event.description.chars().take(80).collect::<String>()
            );
        }
        if analysis.timeline.len() > 15 {
            println!("   ... and {} more events", analysis.timeline.len() - 15);
        }
    }

    // Likely causes
    if !analysis.likely_causes.is_empty() {
        println!("\n{}", "Likely Causes".bold().underline());
        for (i, cause) in analysis.likely_causes.iter().enumerate() {
            let confidence_color = if cause.confidence > 0.7 {
                "green"
            } else if cause.confidence > 0.4 {
                "yellow"
            } else {
                "red"
            };
            let confidence_str = format!("{:.0}%", cause.confidence * 100.0);
            println!(
                "{}. {} {}",
                i + 1,
                cause.description,
                format!("[{}]", confidence_str).color(confidence_color)
            );
            for evidence in &cause.evidence {
                println!("   • {}", evidence.dimmed());
            }
        }
    }

    // Cross-service correlations
    if !analysis.cross_service_correlations.is_empty() {
        println!("\n{}", "Cross-Service Correlations".bold().underline());
        for corr in &analysis.cross_service_correlations {
            println!(
                "• {} ({}): {} entries",
                corr.correlation_type.cyan(),
                corr.key,
                corr.entries.len()
            );
        }
    }

    // Relevant code
    if !analysis.relevant_code.is_empty() {
        println!("\n{}", "Relevant Code".bold().underline());
        for (i, code_ref) in analysis.relevant_code.iter().take(5).enumerate() {
            println!(
                "{}. {}:{}-{}",
                i + 1,
                code_ref.file_path.cyan(),
                code_ref.start_line,
                code_ref.end_line
            );
        }
        if analysis.relevant_code.len() > 5 {
            println!("   ... and {} more", analysis.relevant_code.len() - 5);
        }
    }

    // Relevant logs
    if !analysis.relevant_logs.is_empty() {
        println!("\n{}", "Key Log Entries".bold().underline());
        for (i, log_ref) in analysis.relevant_logs.iter().take(5).enumerate() {
            let ts_str = log_ref
                .timestamp
                .map(|ts| ts.format("%H:%M:%S").to_string())
                .unwrap_or_default();
            println!(
                "{}. {} [{}] {}",
                i + 1,
                ts_str.dimmed(),
                log_ref.level,
                log_ref.message.chars().take(60).collect::<String>()
            );
        }
        if analysis.relevant_logs.len() > 5 {
            println!("   ... and {} more", analysis.relevant_logs.len() - 5);
        }
    }

    // Investigation steps
    if !analysis.investigation_steps.is_empty() {
        println!("\n{}", "Investigation Steps".bold().underline());
        for step in &analysis.investigation_steps {
            println!("{}. {}", step.step, step.action);
            if !step.rationale.is_empty() {
                println!("   {}", step.rationale.dimmed());
            }
        }
    }

    println!("\n{}", "═".repeat(60).bright_blue());
}

/// Print evaluation results in a human-readable format
fn print_eval_results(results: &[ctx::eval::EvalResult], aggregate: &ctx::eval::EvalMetrics) {
    use colored::Colorize;

    println!("{}", "═".repeat(60).bright_blue());
    println!("{}", " Evaluation Results ".bright_blue().bold());
    println!("{}", "═".repeat(60).bright_blue());

    // Print individual results
    for (i, result) in results.iter().enumerate() {
        println!("\n{}. {}", i + 1, result.sample.question.bold());
        println!(
            "   Context Relevance: {:.1}%",
            result.metrics.context_relevance * 100.0
        );
        println!(
            "   Faithfulness:      {:.1}%",
            result.metrics.faithfulness * 100.0
        );
        println!(
            "   Answer Relevance:  {:.1}%",
            result.metrics.answer_relevance * 100.0
        );
        println!(
            "   Overall:           {:.1}%",
            result.metrics.overall * 100.0
        );
    }

    // Print aggregate metrics
    println!("\n{}", "─".repeat(60));
    println!("{}", "Aggregate Metrics".bold().underline());
    println!(
        "Context Relevance: {:.1}%",
        aggregate.context_relevance * 100.0
    );
    println!("Faithfulness:      {:.1}%", aggregate.faithfulness * 100.0);
    println!(
        "Answer Relevance:  {:.1}%",
        aggregate.answer_relevance * 100.0
    );
    println!("{}: {:.1}%", "Overall".bold(), aggregate.overall * 100.0);

    println!("\n{}", "═".repeat(60).bright_blue());
}

/// Print reasoning context (sources, sub-questions, HyDE info) without the answer
fn print_reasoning_context(answer: &ctx::search::ReasoningAnswer) {
    use colored::Colorize;

    // Sub-questions (if any)
    if !answer.sub_questions.is_empty() {
        println!("\n{}", "Sub-questions explored".bold().underline());
        for (i, q) in answer.sub_questions.iter().enumerate() {
            println!("{}. {}", i + 1, q.dimmed());
        }
    }

    // HyDE info
    if answer.used_hyde {
        println!("\n{}", "HyDE".bold().underline());
        if let Some(ref doc) = answer.hypothetical_doc {
            let preview: String = doc.chars().take(200).collect();
            println!(
                "{}",
                format!("Generated hypothetical code for retrieval: {}...", preview).dimmed()
            );
        }
    }

    // Context sources
    if !answer.context.is_empty() {
        println!("\n{}", "Sources".bold().underline());
        for (i, result) in answer.context.iter().take(5).enumerate() {
            println!(
                "{}. {}:{}-{} [score: {:.3}]",
                i + 1,
                result.file_path.cyan(),
                result.start_line,
                result.end_line,
                result.score
            );
        }
        if answer.context.len() > 5 {
            println!("   ... and {} more sources", answer.context.len() - 5);
        }
    }
}

/// Ensure embeddings are configured, prompting the user if necessary
/// Validate rerank configuration on startup and log warnings if potentially misconfigured
fn validate_rerank_config(config: &Config) {
    // Only check if reranking is explicitly enabled
    if !config.embedding.rerank.enabled {
        return;
    }

    // Get the API base URL (prefer rerank-specific, fallback to embedding)
    let api_base = config
        .embedding
        .rerank
        .api_base
        .as_ref()
        .or(config.embedding.api_base.as_ref());

    match api_base {
        Some(url) => {
            // Validate URL format
            if !url.starts_with("http://") && !url.starts_with("https://") {
                tracing::warn!(
                    "Reranking enabled but API base URL '{}' is invalid. \
                     Reranking may not work correctly. Use --no-rerank to disable.",
                    url
                );
                return;
            }

            // Log the configured endpoint
            tracing::debug!(
                "Rerank configured: enabled={}, provider={:?}, api_base={}, model={}, top_k={}",
                config.embedding.rerank.enabled,
                config.embedding.rerank.provider,
                url,
                config.embedding.rerank.model,
                config.embedding.rerank.top_k
            );

            // Check if provider is explicitly disabled
            if config.embedding.rerank.provider == ctx::config::RerankProvider::Disabled {
                tracing::warn!(
                    "Reranking is enabled but provider is set to 'disabled'. \
                     Set provider to 'auto', 'openai-compatible', or 'native' to enable."
                );
            }
        }
        None => {
            tracing::warn!(
                "Reranking enabled but no API base URL configured. \
                 Set [embedding.rerank].api_base or [embedding].api_base. \
                 Use --no-rerank to disable reranking."
            );
        }
    }
}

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

/// Check if symbols are enabled and the collection exists, providing helpful feedback
async fn check_symbol_index(config: &Config, index_name: &str, json: bool) -> Result<bool> {
    if !config.symbols.enabled {
        if !json {
            eprintln!(
                "⚠️  Symbol features are disabled in configuration.\n\
                 To enable, set [symbols].enabled = true in ctx.toml"
            );
        }
        return Ok(false);
    }

    let store = ctx::symbols::SymbolStore::new(config.clone(), index_name).await?;
    let exists = store.collection_exists().await?;

    if !exists && !json {
        eprintln!(
            "⚠️  Symbol index not found for '{}'. The codebase may have been indexed \n\
             before symbol extraction was enabled.\n\n\
             To enable symbol features, re-index with:\n\
               ctx index <path> --force\n",
            index_name
        );
    }

    Ok(exists)
}

/// Print web search answer in a human-readable format
fn print_web_search_answer(answer: &ctx::web::WebSearchAnswer) {
    use colored::Colorize;

    println!("{}", "═".repeat(60).bright_blue());
    println!("{}", " Web Search Answer ".bright_blue().bold());
    println!("{}", "═".repeat(60).bright_blue());

    // Answer
    println!("\n{}", answer.answer);

    // Print sources
    print_web_search_sources(answer);

    println!("\n{}", "═".repeat(60).bright_blue());
}

/// Print web search sources (used for streaming mode)
fn print_web_search_sources(answer: &ctx::web::WebSearchAnswer) {
    use colored::Colorize;

    // Web sources
    if !answer.web_sources.is_empty() {
        println!("\n{}", "Web Sources".bold().underline());
        for (i, source) in answer.web_sources.iter().enumerate() {
            println!(
                "{}. {} - {}",
                i + 1,
                source.title.cyan(),
                source.url.dimmed()
            );
        }
    }

    // Code references
    if !answer.code_references.is_empty() {
        println!("\n{}", "Code References".bold().underline());
        for (i, code) in answer.code_references.iter().take(3).enumerate() {
            println!(
                "{}. {}:{}-{}",
                i + 1,
                code.file_path.cyan(),
                code.start_line,
                code.end_line
            );
        }
        if answer.code_references.len() > 3 {
            println!("   ... and {} more", answer.code_references.len() - 3);
        }
    }
}

/// Format web search answer as markdown
fn format_web_search_markdown(answer: &ctx::web::WebSearchAnswer, query: &str) -> String {
    let mut output = String::new();

    output.push_str(&format!("# Web Search: {}\n\n", query));
    output.push_str(&format!("{}\n\n", answer.answer));

    if !answer.web_sources.is_empty() {
        output.push_str("## Sources\n\n");
        for (i, source) in answer.web_sources.iter().enumerate() {
            output.push_str(&format!("{}. [{}]({})\n", i + 1, source.title, source.url));
        }
        output.push('\n');
    }

    if !answer.code_references.is_empty() {
        output.push_str("## Code References\n\n");
        for code in &answer.code_references {
            output.push_str(&format!(
                "### {} (lines {}-{})\n```\n{}\n```\n\n",
                code.file_path, code.start_line, code.end_line, code.content
            ));
        }
    }

    output
}

/// Print research report in a human-readable format
fn print_research_report(report: &ctx::web::ResearchReport) {
    use colored::Colorize;

    println!("{}", "═".repeat(60).bright_blue());
    println!("{}", " Research Report ".bright_blue().bold());
    println!("{}", "═".repeat(60).bright_blue());

    // Topic
    println!("\n{}: {}", "Topic".bold(), report.topic);
    println!(
        "{}: {:.0}%",
        "Coverage".bold(),
        report.coverage_score * 100.0
    );

    // Summary
    println!("\n{}", "Summary".bold().underline());
    println!("{}", report.summary);

    // Sections
    for section in &report.sections {
        println!("\n{}", section.heading.bold().underline());
        println!("{}", section.content);
    }

    // Sources
    if !report.sources.is_empty() {
        println!("\n{}", "Sources".bold().underline());
        for (i, source) in report.sources.iter().take(10).enumerate() {
            println!(
                "{}. {} - {}",
                i + 1,
                source.title.cyan(),
                source.url.dimmed()
            );
        }
        if report.sources.len() > 10 {
            println!("   ... and {} more sources", report.sources.len() - 10);
        }
    }

    // Code references
    if !report.code_references.is_empty() {
        println!("\n{}", "Code References".bold().underline());
        for (i, code) in report.code_references.iter().take(5).enumerate() {
            println!(
                "{}. {}:{}-{}",
                i + 1,
                code.file_path.cyan(),
                code.start_line,
                code.end_line
            );
        }
        if report.code_references.len() > 5 {
            println!("   ... and {} more", report.code_references.len() - 5);
        }
    }

    // Queries used
    if !report.queries.is_empty() {
        println!("\n{}", "Search Queries Used".bold().underline());
        for query in &report.queries {
            println!("• {}", query.dimmed());
        }
    }

    println!("\n{}", "═".repeat(60).bright_blue());
}

/// Format research report as markdown
fn format_research_markdown(report: &ctx::web::ResearchReport) -> String {
    let mut output = String::new();

    output.push_str(&format!("# Research Report: {}\n\n", report.topic));
    output.push_str(&format!(
        "**Coverage Score**: {:.0}%\n\n",
        report.coverage_score * 100.0
    ));
    output.push_str(&format!(
        "**Generated**: {}\n\n",
        report.generated_at.format("%Y-%m-%d %H:%M:%S UTC")
    ));

    output.push_str("## Executive Summary\n\n");
    output.push_str(&format!("{}\n\n", report.summary));

    for section in &report.sections {
        output.push_str(&format!(
            "## {}\n\n{}\n\n",
            section.heading, section.content
        ));
    }

    if !report.code_references.is_empty() {
        output.push_str("## Code References\n\n");
        for code in &report.code_references {
            output.push_str(&format!(
                "### {} (lines {}-{})\n```\n{}\n```\n\n",
                code.file_path, code.start_line, code.end_line, code.content
            ));
        }
    }

    output.push_str("## Sources\n\n");
    for (i, source) in report.sources.iter().enumerate() {
        output.push_str(&format!("{}. [{}]({})\n", i + 1, source.title, source.url));
    }
    output.push('\n');

    output.push_str("## Search Queries Used\n\n");
    for query in &report.queries {
        output.push_str(&format!("- {}\n", query));
    }

    output
}

/// Extract domain name from URL for use as collection name
fn extract_domain_name(url: &str) -> String {
    url.trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or("docs")
        .replace('.', "-")
        .to_string()
}

/// Print documentation summary in a human-readable format
/// Print docs summary metadata after streaming (without the overview text)
fn print_docs_summary_meta(summary: &ctx::docs::DocsSummary) {
    use colored::Colorize;

    // Table of Contents
    if !summary.toc.is_empty() {
        println!("{}", "Contents".bold().underline());
        for entry in &summary.toc {
            let indent = "  ".repeat((entry.level - 1) as usize);
            println!("{}• {}", indent, entry.title);
        }
    }

    // Sections
    if !summary.sections.is_empty() {
        println!("\n{}", "Sections".bold().underline());
        for section in &summary.sections {
            println!("\n{}", section.title.cyan().bold());
            if let Some(ref path) = section.path {
                println!("  {}", path.dimmed());
            }
            println!("  {}", section.summary);

            if !section.key_points.is_empty() {
                println!("  {}:", "Key points".italic());
                for point in &section.key_points {
                    println!("    • {}", point);
                }
            }
        }
    }

    println!("\n{}", "═".repeat(60).bright_blue());
}

/// Parse a symbol kind string into a SymbolKind enum
fn parse_symbol_kind(kind: &str) -> Option<SymbolKind> {
    match kind.to_lowercase().as_str() {
        "function" | "fn" | "func" => Some(SymbolKind::Function),
        "method" => Some(SymbolKind::Method),
        "class" => Some(SymbolKind::Class),
        "struct" => Some(SymbolKind::Struct),
        "trait" => Some(SymbolKind::Trait),
        "interface" => Some(SymbolKind::Interface),
        "type" | "typedef" | "typealias" => Some(SymbolKind::Type),
        "constant" | "const" => Some(SymbolKind::Constant),
        "variable" | "var" | "let" => Some(SymbolKind::Variable),
        "module" | "mod" | "namespace" => Some(SymbolKind::Module),
        "enum" => Some(SymbolKind::Enum),
        "field" | "property" => Some(SymbolKind::Field),
        _ => None,
    }
}

/// Print symbol search results in a human-readable format
fn print_symbol_results(results: &[ctx::symbols::SymbolSearchResult]) {
    use colored::Colorize;

    for result in results {
        let symbol = &result.symbol;
        let kind_str = symbol.kind.as_str();
        let visibility_str = symbol.visibility.as_str();

        let location = format!(
            "{}:{}-{}",
            symbol.file_path, symbol.start_line, symbol.end_line
        );

        println!(
            "{} {} {} [score: {:.3}]",
            kind_str.cyan(),
            symbol.qualified_name.bold(),
            visibility_str.dimmed(),
            result.score
        );
        println!("  📍 {}", location.dimmed());

        if let Some(ref sig) = symbol.signature {
            let sig_preview: String = sig.chars().take(80).collect();
            println!("  📝 {}", sig_preview);
        }

        if let Some(ref containing) = symbol.containing_type {
            println!("  📦 in {}", containing.dimmed());
        }

        println!();
    }
}

/// Print call graph in a tree format
fn print_call_graph(node: &ctx::symbols::CallGraphNode, direction: ctx::symbols::CallDirection) {
    use colored::Colorize;

    let direction_label = match direction {
        ctx::symbols::CallDirection::Callers => "callers",
        ctx::symbols::CallDirection::Callees => "callees",
        ctx::symbols::CallDirection::Both => "call graph",
    };

    println!("{} of {}:", direction_label.bold(), node.name.cyan().bold());

    if node.file_path.is_empty() {
        println!("  ⚠️  Symbol not found in index\n");
        return;
    }

    let location = if node.line > 0 {
        format!("{}:{}", node.file_path, node.line)
    } else {
        node.file_path.clone()
    };
    println!("  📍 {}", location.dimmed());

    if node.children.is_empty() {
        println!("\n  No {} found", direction_label);
    } else {
        println!();
        print_call_graph_tree(&node.children, "", true);
    }
}

fn print_call_graph_tree(nodes: &[ctx::symbols::CallGraphNode], prefix: &str, _is_last_set: bool) {
    use colored::Colorize;

    for (i, node) in nodes.iter().enumerate() {
        let is_last = i == nodes.len() - 1;
        let connector = if is_last { "└── " } else { "├── " };
        let child_prefix = if is_last { "    " } else { "│   " };

        let location = if node.line > 0 {
            format!("{}:{}", node.file_path, node.line)
        } else if !node.file_path.is_empty() {
            node.file_path.clone()
        } else {
            "(external)".to_string()
        };

        println!(
            "{}{}{}  {}",
            prefix,
            connector.dimmed(),
            node.name.cyan(),
            location.dimmed()
        );

        if !node.children.is_empty() {
            let new_prefix = format!("{}{}", prefix, child_prefix);
            print_call_graph_tree(&node.children, &new_prefix, is_last);
        }
    }
}

/// Print references to a symbol
fn print_references(references: &[ctx::symbols::Symbol], symbol_name: &str) {
    use colored::Colorize;

    println!(
        "{} references to {}:\n",
        references.len(),
        symbol_name.cyan().bold()
    );

    for symbol in references {
        let location = format!("{}:{}", symbol.file_path, symbol.start_line);
        println!(
            "  {} {} {}",
            symbol.kind.as_str().cyan(),
            symbol.qualified_name.bold(),
            location.dimmed()
        );
        if let Some(ref sig) = symbol.signature {
            let sig_preview: String = sig.chars().take(60).collect();
            println!("    {}", sig_preview.dimmed());
        }
    }
}

/// Print a symbol definition
fn print_definition(symbol: &ctx::symbols::Symbol) {
    use colored::Colorize;

    println!("{}", "Definition found:".bold());
    println!();

    let location = format!(
        "{}:{}-{}",
        symbol.file_path, symbol.start_line, symbol.end_line
    );
    println!(
        "  {} {} {}",
        symbol.kind.as_str().cyan(),
        symbol.qualified_name.bold(),
        symbol.visibility.as_str().dimmed()
    );
    println!("  📍 {}", location);

    if let Some(ref sig) = symbol.signature {
        println!("  📝 {}", sig);
    }

    if let Some(ref containing) = symbol.containing_type {
        println!("  📦 in {}", containing.dimmed());
    }
}

/// Print implementations of a trait/interface
fn print_implementations(implementations: &[ctx::symbols::Symbol], trait_name: &str) {
    use colored::Colorize;

    println!(
        "{} implementations of {}:\n",
        implementations.len(),
        trait_name.cyan().bold()
    );

    for symbol in implementations {
        let location = format!("{}:{}", symbol.file_path, symbol.start_line);
        println!(
            "  {} {} {}",
            symbol.kind.as_str().cyan(),
            symbol.qualified_name.bold(),
            location.dimmed()
        );
        if let Some(ref sig) = symbol.signature {
            let sig_preview: String = sig.chars().take(60).collect();
            println!("    {}", sig_preview.dimmed());
        }
    }
}

/// Print impact analysis results
fn print_impact_analysis(impact: &ctx::symbols::ImpactAnalysisResult) {
    use colored::Colorize;

    println!("{}", "═".repeat(60).bright_blue());
    println!("{}", " Impact Analysis ".bright_blue().bold());
    println!("{}", "═".repeat(60).bright_blue());

    println!("\n{}: {}", "Symbol".bold(), impact.symbol.cyan());
    println!(
        "{}: {:.1}%",
        "Impact Score".bold(),
        impact.impact_score * 100.0
    );

    // Direct callers
    if !impact.direct_callers.is_empty() {
        println!(
            "\n{} ({}):",
            "Direct Callers".bold().underline(),
            impact.direct_callers.len()
        );
        for caller in &impact.direct_callers {
            let location = format!("{}:{}", caller.file_path, caller.line);
            println!("  • {} {}", caller.name.cyan(), location.dimmed());
        }
    }

    // Transitive callers
    if !impact.transitive_callers.is_empty() {
        println!(
            "\n{} ({}):",
            "Transitive Callers".bold().underline(),
            impact.transitive_callers.len()
        );
        for caller in &impact.transitive_callers {
            let location = format!("{}:{}", caller.file_path, caller.line);
            let depth_indicator = "  ".repeat(caller.depth as usize);
            println!(
                "{}• {} {}",
                depth_indicator,
                caller.name.cyan(),
                location.dimmed()
            );
        }
    }

    // Affected files
    if !impact.affected_files.is_empty() {
        println!(
            "\n{} ({}):",
            "Affected Files".bold().underline(),
            impact.affected_files.len()
        );
        for file in &impact.affected_files {
            println!("  📄 {}", file);
        }
    }

    // Summary
    let total_affected = impact.direct_callers.len() + impact.transitive_callers.len();
    if total_affected == 0 {
        println!("\n{}", "No dependencies found - safe to modify.".green());
    } else if impact.impact_score < 0.3 {
        println!("\n{}", "Low impact - few dependencies.".green());
    } else if impact.impact_score < 0.6 {
        println!(
            "\n{}",
            "Moderate impact - consider testing affected code.".yellow()
        );
    } else {
        println!(
            "\n{}",
            "High impact - changes may affect many parts of the codebase.".red()
        );
    }
}

/// Print diff analysis results
fn print_diff_analysis(diff: &ctx::git::DiffAnalysis) {
    use colored::Colorize;

    println!("{}", "═".repeat(60).bright_blue());
    println!("{}", " Diff Analysis ".bright_blue().bold());
    println!("{}", "═".repeat(60).bright_blue());

    println!("\n{}: {}..{}", "Range".bold(), diff.base_ref, diff.head_ref);
    println!(
        "{}: {} files ({} added, {} modified, {} deleted)",
        "Changes".bold(),
        diff.changed_files.len(),
        diff.summary.files_added,
        diff.summary.files_modified,
        diff.summary.files_deleted
    );
    println!(
        "{}: +{} -{}\n",
        "Lines".bold(),
        diff.total_additions.to_string().green(),
        diff.total_deletions.to_string().red()
    );

    println!("{}", "Changed Files".bold().underline());
    for file in &diff.changed_files {
        let change_indicator = match file.change_type {
            ctx::git::ChangeType::Added => "+".green(),
            ctx::git::ChangeType::Deleted => "-".red(),
            ctx::git::ChangeType::Modified => "M".yellow(),
            ctx::git::ChangeType::Renamed => "R".cyan(),
            ctx::git::ChangeType::Copied => "C".cyan(),
        };
        println!(
            "  {} {} (+{} -{})",
            change_indicator,
            file.path,
            file.additions.to_string().green(),
            file.deletions.to_string().red()
        );
    }
}

/// Print file impact analysis results
fn print_file_impact_analysis(impact: &ctx::git::FileImpactAnalysis) {
    use colored::Colorize;

    println!("{}", "═".repeat(60).bright_blue());
    println!("{}", " Code Impact Analysis ".bright_blue().bold());
    println!("{}", "═".repeat(60).bright_blue());

    let risk_color = match impact.risk_level {
        ctx::git::RiskLevel::Low => "green",
        ctx::git::RiskLevel::Medium => "yellow",
        ctx::git::RiskLevel::High => "red",
        ctx::git::RiskLevel::Critical => "bright_red",
    };

    println!(
        "\n{}: {} ({:.0}%)",
        "Risk Level".bold(),
        impact.risk_level.as_str().to_uppercase().color(risk_color),
        impact.overall_impact_score * 100.0
    );
    println!(
        "{}: {}",
        "Total Affected Files".bold(),
        impact.total_affected_files
    );

    if !impact.file_impacts.is_empty() {
        println!("\n{}", "Per-File Impact".bold().underline());
        for file_impact in &impact.file_impacts {
            let score_color = if file_impact.impact_score < 0.3 {
                "green"
            } else if file_impact.impact_score < 0.6 {
                "yellow"
            } else {
                "red"
            };
            println!(
                "  📄 {} [{}]",
                file_impact.file.cyan(),
                format!("{:.0}%", file_impact.impact_score * 100.0).color(score_color)
            );
            println!(
                "     Symbols: {}, Direct callers: {}, Transitive: {}",
                file_impact.symbols.len(),
                file_impact.direct_caller_count,
                file_impact.transitive_caller_count
            );
            if !file_impact.dependent_files.is_empty() {
                println!(
                    "     Dependent files: {}",
                    file_impact.dependent_files.len()
                );
            }
        }
    }

    if !impact.recommendations.is_empty() {
        println!("\n{}", "Recommendations".bold().underline());
        for rec in &impact.recommendations {
            println!("  {}", rec);
        }
    }
}

/// Print blame search results
fn print_blame_search_results(results: &[(String, ctx::git::BlameEntry)], query: &str) {
    use colored::Colorize;

    println!("{}", "═".repeat(60).bright_blue());
    println!(
        "{}",
        format!(" Blame Search: '{}' ", query).bright_blue().bold()
    );
    println!("{}", "═".repeat(60).bright_blue());

    if results.is_empty() {
        println!("\nNo matches found for '{}'", query);
        return;
    }

    println!("\nFound {} matching commits:\n", results.len());

    for (file, entry) in results {
        let timestamp = chrono::DateTime::from_timestamp(entry.timestamp, 0)
            .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_else(|| "Unknown date".to_string());

        println!(
            "{} {} {}",
            entry.short_sha.yellow(),
            entry.message.chars().take(50).collect::<String>().bold(),
            timestamp.dimmed()
        );
        println!(
            "  📄 {}:{}-{}  👤 {}",
            file.cyan(),
            entry.start_line,
            entry.end_line,
            entry.author.dimmed()
        );
    }
}

/// Print single file impact
fn print_file_impact(impact: &ctx::git::FileImpact) {
    use colored::Colorize;

    println!("{}", "═".repeat(60).bright_blue());
    println!("{}", " File Impact Analysis ".bright_blue().bold());
    println!("{}", "═".repeat(60).bright_blue());

    let score_color = if impact.impact_score < 0.3 {
        "green"
    } else if impact.impact_score < 0.6 {
        "yellow"
    } else {
        "red"
    };

    println!("\n{}: {}", "File".bold(), impact.file.cyan());
    println!(
        "{}: {}",
        "Impact Score".bold(),
        format!("{:.0}%", impact.impact_score * 100.0).color(score_color)
    );

    if !impact.symbols.is_empty() {
        println!(
            "\n{} ({}):",
            "Symbols Defined".bold().underline(),
            impact.symbols.len()
        );
        for symbol in &impact.symbols {
            println!("  • {}", symbol);
        }
    }

    println!(
        "\n{}: {} direct, {} transitive",
        "Callers".bold(),
        impact.direct_caller_count,
        impact.transitive_caller_count
    );

    if !impact.dependent_files.is_empty() {
        println!(
            "\n{} ({}):",
            "Dependent Files".bold().underline(),
            impact.dependent_files.len()
        );
        for file in &impact.dependent_files {
            println!("  📄 {}", file);
        }
    }

    // Summary
    if impact.direct_caller_count == 0 && impact.transitive_caller_count == 0 {
        println!("\n{}", "No dependencies found - safe to modify.".green());
    } else if impact.impact_score < 0.3 {
        println!("\n{}", "Low impact - few dependencies.".green());
    } else if impact.impact_score < 0.6 {
        println!(
            "\n{}",
            "Moderate impact - consider testing affected code.".yellow()
        );
    } else {
        println!(
            "\n{}",
            "High impact - changes may affect many parts of the codebase.".red()
        );
    }
}

/// Print type implementations (e.g., "impl Trait for Type")
fn print_type_implementations(implementations: &[ctx::symbols::Symbol], pattern: &str) {
    use colored::Colorize;

    println!("{}", "═".repeat(60).bright_blue());
    println!(
        "{}",
        format!(" Type Implementations: '{}' ", pattern)
            .bright_blue()
            .bold()
    );
    println!("{}", "═".repeat(60).bright_blue());

    println!("\nFound {} implementations:\n", implementations.len());

    for symbol in implementations {
        let location = format!("{}:{}", symbol.file_path, symbol.start_line);
        let impl_str = symbol
            .signature
            .as_deref()
            .unwrap_or(&symbol.qualified_name);
        println!("  {} {}", impl_str.cyan(), location.dimmed());

        if !symbol.relations.implements.is_empty() {
            for trait_name in &symbol.relations.implements {
                println!("    → implements {}", trait_name.yellow());
            }
        }
    }
}

/// Print type hierarchy tree
fn print_type_hierarchy(node: &ctx::symbols::TypeHierarchyNode) {
    use colored::Colorize;

    println!("{}", "═".repeat(60).bright_blue());
    println!("{}", " Type Hierarchy ".bright_blue().bold());
    println!("{}", "═".repeat(60).bright_blue());

    let kind_str = node.kind.as_ref().map(|k| k.as_str()).unwrap_or("type");
    println!("\n{} ({})", node.name.cyan().bold(), kind_str.dimmed());

    if let Some(ref file_path) = node.file_path {
        if !file_path.is_empty() {
            let location = if let Some(line) = node.line {
                format!("{}:{}", file_path, line)
            } else {
                file_path.clone()
            };
            println!("  📍 {}", location.dimmed());
        }
    }

    if node.children.is_empty() {
        println!("\n  No related types found in hierarchy");
    } else {
        println!();
        print_type_hierarchy_tree(&node.children, "", true);
    }
}

fn print_type_hierarchy_tree(
    nodes: &[ctx::symbols::TypeHierarchyNode],
    prefix: &str,
    _is_last_set: bool,
) {
    use colored::Colorize;

    for (i, node) in nodes.iter().enumerate() {
        let is_last = i == nodes.len() - 1;
        let connector = if is_last { "└── " } else { "├── " };
        let child_prefix = if is_last { "    " } else { "│   " };

        let location = match (&node.file_path, node.line) {
            (Some(fp), Some(line)) if !fp.is_empty() => format!("{}:{}", fp, line),
            (Some(fp), None) if !fp.is_empty() => fp.clone(),
            _ => "(external)".to_string(),
        };

        let kind_str = node.kind.as_ref().map(|k| k.as_str()).unwrap_or("type");
        println!(
            "{}{}{} ({})  {}",
            prefix,
            connector.dimmed(),
            node.name.cyan(),
            kind_str.dimmed(),
            location.dimmed()
        );

        if !node.children.is_empty() {
            let new_prefix = format!("{}{}", prefix, child_prefix);
            print_type_hierarchy_tree(&node.children, &new_prefix, is_last);
        }
    }
}

/// Print generic type instantiations
fn print_generic_instantiations(
    instantiations: &[ctx::symbols::GenericInstantiation],
    generic_name: &str,
) {
    use colored::Colorize;

    println!("{}", "═".repeat(60).bright_blue());
    println!(
        "{}",
        format!(" Generic Instantiations: '{}' ", generic_name)
            .bright_blue()
            .bold()
    );
    println!("{}", "═".repeat(60).bright_blue());

    println!("\nFound {} instantiations:\n", instantiations.len());

    // Group by type argument for clearer display
    let mut by_type: std::collections::HashMap<&str, Vec<&ctx::symbols::GenericInstantiation>> =
        std::collections::HashMap::new();

    for inst in instantiations {
        for arg in &inst.type_arguments {
            by_type.entry(arg.as_str()).or_default().push(inst);
        }
    }

    // Print grouped by type argument
    for (type_arg, instances) in &by_type {
        println!("  {}<{}>", generic_name.cyan(), type_arg.yellow());
        for inst in instances.iter().take(5) {
            let location = format!("{}:{}", inst.file_path, inst.line);
            let context_preview: String = inst.context.chars().take(40).collect();
            println!(
                "    └─ {} {}",
                if context_preview.is_empty() {
                    "(unknown)".to_string()
                } else {
                    context_preview
                },
                location.dimmed()
            );
        }
        if instances.len() > 5 {
            println!("    └─ ... and {} more", instances.len() - 5);
        }
        println!();
    }
}
