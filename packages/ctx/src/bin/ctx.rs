use anyhow::Result;
use clap::Parser;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use ctx::cli::{Cli, Commands, ConfigAction, PipelineType};
use ctx::indexer::{
    compute_file_hash, compute_file_hashes_parallel, FileDiscovery, FileWatcher, IndexState,
    IndexingPipeline, IndexStateStorage, JsonFileStorage, SwiftidePipeline, WatchEvent,
};
use ctx::mcp::McpServer;
use ctx::search::{
    format_results, group_results_by_file, HybridSearch, QueryContext, SearchEngine, SearchFilter,
};
use ctx_core::config::{home_config_path, Config};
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
            quiet,
            exclude_tests,
            with_symbols,
        } => {
            // Check if embeddings are configured
            ensure_embeddings_configured(&mut config).await?;

            // Apply capture_images flag to PDF config
            if capture_images {
                config.pdf.capture_images = true;
            }

            // Apply exclude_tests flag to indexing config
            config.indexing.exclude_tests = exclude_tests;

            // Apply --with-symbols flag to enable symbol extraction
            if with_symbols {
                #[cfg(feature = "symbols")]
                {
                    config.symbols.enabled = true;
                    config.symbols.extract_calls = true;
                    config.symbols.extract_types = true;
                    tracing::info!("Symbol extraction enabled via --with-symbols flag");
                }
                #[cfg(not(feature = "symbols"))]
                {
                    tracing::warn!(
                        "--with-symbols flag used but ctx was compiled without the 'symbols' feature. \
                        Rebuild with 'cargo build --features symbols' to enable symbol extraction."
                    );
                }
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
                    swiftide.index(&path, &index_name, force, quiet).await?
                }
                PipelineType::Primitive => {
                    let primitive = IndexingPipeline::new(config);
                    primitive.index(&path, &index_name, force, quiet).await?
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
            group_by_file: group_by_file_flag,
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
            let filter = SearchFilter {
                content_types,
                exclude_content_types,
                languages,
                file_patterns,
                exclude_patterns,
            };

            let context = QueryContext::for_code_search();

            let results = if hybrid && config.probe.enabled {
                // Use hybrid search combining semantic + lexical via probe
                let root_path = std::env::current_dir()?;
                let hybrid_engine = HybridSearch::with_rrf_k(&root_path, config.probe.rrf_k);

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
            let file_groups = if group_by_file_flag {
                Some(group_results_by_file(&results))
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
            no_initial_sync,
            exclude_tests,
            with_symbols,
        } => {
            // Check if embeddings are configured
            ensure_embeddings_configured(&mut config).await?;

            // Apply exclude_tests flag to indexing config
            config.indexing.exclude_tests = exclude_tests;

            // Apply --with-symbols flag to enable symbol extraction
            if with_symbols {
                #[cfg(feature = "symbols")]
                {
                    config.symbols.enabled = true;
                    config.symbols.extract_calls = true;
                    config.symbols.extract_types = true;
                    tracing::info!("Symbol extraction enabled via --with-symbols flag");
                }
                #[cfg(not(feature = "symbols"))]
                {
                    tracing::warn!(
                        "--with-symbols flag used but ctx was compiled without the 'symbols' feature. \
                        Rebuild with 'cargo build --features symbols' to enable symbol extraction."
                    );
                }
            }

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

            // Load or create index state for delta detection
            let collection_name = format!("{}_{}", config.qdrant.collection_prefix, &index_name);
            let state_storage = JsonFileStorage::for_project(&root, &collection_name);
            let mut index_state = if force {
                // Force flag: start fresh
                IndexState::new(&collection_name)
            } else {
                state_storage.load().unwrap_or_else(|e| {
                    tracing::warn!("Failed to load index state: {}, starting fresh", e);
                    IndexState::new(&collection_name)
                })
            };
            tracing::info!(
                "Loaded index state with {} tracked files",
                index_state.file_count()
            );

            // Perform initial indexing and set up pipeline for watch events
            // Note: Watch mode uses the primitive pipeline for incremental updates
            // as it has better support for single-file re-indexing
            let primitive_pipeline = IndexingPipeline::new(config.clone());

            let summary = match pipeline {
                PipelineType::Swiftide => {
                    let swiftide = SwiftidePipeline::new(config.clone());
                    swiftide.index(&root, &index_name, force, false).await?
                }
                PipelineType::Primitive => {
                    primitive_pipeline.index(&root, &index_name, force, false).await?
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

            // Statistics for watch session
            let mut files_indexed = 0u64;
            let mut files_skipped = 0u64;
            let mut files_deleted = 0u64;
            let mut state_dirty = false;

            // Initial sync: scan for files that changed while watcher was not running
            if !no_initial_sync && !force {
                println!("\n🔍 Scanning for changes since last run...");
                let discovery = FileDiscovery::new(config.indexing.clone());
                match discovery.discover(&root) {
                    Ok(current_files) => {
                        let mut sync_needed = Vec::new();
                        let mut removed_files = Vec::new();

                        // Compute hashes in parallel for better performance on large codebases
                        let hash_results = compute_file_hashes_parallel(&current_files);

                        // Check current files against stored state
                        for (file, hash_result) in hash_results {
                            let rel_path = file
                                .strip_prefix(&root)
                                .unwrap_or(&file)
                                .to_string_lossy()
                                .to_string();

                            match hash_result {
                                Ok(hash) => {
                                    if index_state.needs_indexing(&rel_path, &hash) {
                                        sync_needed.push((file.clone(), rel_path, hash));
                                    }
                                }
                                Err(e) => {
                                    tracing::warn!("Failed to hash {}: {}", rel_path, e);
                                }
                            }
                        }

                        // Check for deleted files (in state but not on disk)
                        let current_rel_paths: std::collections::HashSet<String> = current_files
                            .iter()
                            .filter_map(|f| {
                                f.strip_prefix(&root)
                                    .ok()
                                    .map(|p| p.to_string_lossy().to_string())
                            })
                            .collect();

                        for indexed_path in index_state.indexed_files() {
                            if !current_rel_paths.contains(indexed_path) {
                                removed_files.push(indexed_path.to_string());
                            }
                        }

                        // Process files that need syncing
                        if !sync_needed.is_empty() || !removed_files.is_empty() {
                            println!(
                                "   Found {} changed, {} removed files",
                                sync_needed.len(),
                                removed_files.len()
                            );

                            // Index changed files
                            for (file_path, rel_path, hash) in sync_needed {
                                println!("📝 Syncing: {}", rel_path);
                                let old_chunk_ids = index_state.get_chunk_ids(&rel_path);

                                match primitive_pipeline
                                    .index_single_file_with_ids(&file_path, &index_name, old_chunk_ids)
                                    .await
                                {
                                    Ok((chunks, chunk_ids)) => {
                                        println!("   ✓ {} chunks", chunks);
                                        index_state.update_file(&rel_path, hash, chunk_ids);
                                        files_indexed += 1;
                                        state_dirty = true;
                                    }
                                    Err(e) => {
                                        println!("   ✗ Error: {}", e);
                                    }
                                }
                            }

                            // Remove deleted files
                            for rel_path in removed_files {
                                println!("🗑 Removing: {}", rel_path);
                                if let Some(chunk_ids) = index_state.get_chunk_ids(&rel_path) {
                                    if !chunk_ids.is_empty() {
                                        if let Err(e) = primitive_pipeline
                                            .remove_file_by_chunk_ids(chunk_ids, &index_name)
                                            .await
                                        {
                                            println!("   ✗ Error: {}", e);
                                            continue;
                                        }
                                    }
                                }
                                index_state.remove_file(&rel_path);
                                files_deleted += 1;
                                state_dirty = true;
                            }

                            // Save state after sync
                            if let Err(e) = state_storage.save(&index_state) {
                                tracing::warn!("Failed to save index state after sync: {}", e);
                            } else {
                                state_dirty = false;
                            }

                            println!("   ✓ Initial sync complete");
                        } else {
                            println!("   ✓ No changes detected");
                        }
                    }
                    Err(e) => {
                        tracing::warn!("Failed to discover files for initial sync: {}", e);
                    }
                }
            }

            // Start file watcher
            let watcher = FileWatcher::new(config.indexing.clone(), root.clone(), debounce);
            let (_debouncer, rx) = watcher.watch()?;

            println!("\n👀 Watching for changes... (Ctrl+C to stop)\n");

            // Process events using the primitive pipeline for incremental updates
            while running.load(Ordering::SeqCst) {
                // Use recv_timeout to allow checking the running flag
                match rx.recv_timeout(std::time::Duration::from_millis(100)) {
                    Ok(event) => {
                        match event {
                            WatchEvent::Modified(file_path) => {
                                // Get path relative to root for state tracking
                                let rel_path = file_path
                                    .strip_prefix(&root)
                                    .unwrap_or(&file_path)
                                    .to_string_lossy()
                                    .to_string();

                                // Compute hash to check if content actually changed
                                match compute_file_hash(&file_path) {
                                    Ok(hash) => {
                                        if !index_state.needs_indexing(&rel_path, &hash) {
                                            // Hash unchanged - file was touched but not modified
                                            tracing::debug!(
                                                "Skipping {} (hash unchanged)",
                                                rel_path
                                            );
                                            files_skipped += 1;
                                            continue;
                                        }

                                        // Content changed - re-index
                                        println!("📝 Re-indexing: {}", rel_path);

                                        // Get old chunk IDs for efficient deletion
                                        let old_chunk_ids = index_state.get_chunk_ids(&rel_path);

                                        match primitive_pipeline
                                            .index_single_file_with_ids(
                                                &file_path,
                                                &index_name,
                                                old_chunk_ids,
                                            )
                                            .await
                                        {
                                            Ok((chunks, chunk_ids)) => {
                                                println!("   ✓ {} chunks created", chunks);
                                                // Update state with new chunk IDs
                                                index_state.update_file(&rel_path, hash, chunk_ids);
                                                files_indexed += 1;
                                                state_dirty = true;
                                            }
                                            Err(e) => {
                                                println!("   ✗ Error: {}", e);
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        tracing::warn!(
                                            "Failed to hash {}: {}",
                                            rel_path,
                                            e
                                        );
                                    }
                                }
                            }
                            WatchEvent::Deleted(file_path) => {
                                let rel_path = file_path
                                    .strip_prefix(&root)
                                    .unwrap_or(&file_path)
                                    .to_string_lossy()
                                    .to_string();

                                println!("🗑 Removing from index: {}", rel_path);

                                // Use stored chunk IDs for efficient deletion if available
                                let result = if let Some(chunk_ids) =
                                    index_state.get_chunk_ids(&rel_path)
                                {
                                    if !chunk_ids.is_empty() {
                                        primitive_pipeline
                                            .remove_file_by_chunk_ids(chunk_ids, &index_name)
                                            .await
                                    } else {
                                        primitive_pipeline
                                            .remove_file_from_index(&file_path, &index_name)
                                            .await
                                    }
                                } else {
                                    primitive_pipeline
                                        .remove_file_from_index(&file_path, &index_name)
                                        .await
                                };

                                match result {
                                    Ok(()) => {
                                        println!("   ✓ Removed");
                                        index_state.remove_file(&rel_path);
                                        files_deleted += 1;
                                        state_dirty = true;
                                    }
                                    Err(e) => {
                                        println!("   ✗ Error: {}", e);
                                    }
                                }
                            }
                        }

                        // Save state periodically (every 10 changes)
                        if state_dirty && (files_indexed + files_deleted).is_multiple_of(10) {
                            if let Err(e) = state_storage.save(&index_state) {
                                tracing::warn!("Failed to save index state: {}", e);
                            } else {
                                state_dirty = false;
                            }
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        // Continue loop to check running flag
                        continue;
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                        tracing::warn!("File watcher channel disconnected");
                        break;
                    }
                }
            }

            // Save final state on shutdown
            if state_dirty {
                if let Err(e) = state_storage.save(&index_state) {
                    tracing::warn!("Failed to save index state on shutdown: {}", e);
                } else {
                    tracing::info!("Index state saved");
                }
            }

            println!("\nWatcher stopped.");
            println!(
                "  Files indexed: {}, skipped: {}, deleted: {}",
                files_indexed, files_skipped, files_deleted
            );
        }

        Commands::Config { action } => {
            match action {
                Some(ConfigAction::Get { key }) => {
                    if let Some(value) = config.get(&key) {
                        println!("{}", value);
                    } else {
                        eprintln!("Unknown config key: {}", key);
                        std::process::exit(1);
                    }
                }
                Some(ConfigAction::Set { key, value }) => {
                    config.set(&key, &value)?;
                    config.save()?;
                    println!("Set {} = {}", key, value);
                }
                None => {
                    // Show entire config
                    println!("{}", config.display()?);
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
            quiet: _quiet,
            output,
        } => {
            // Build configuration from provided options
            let mut init_config = Config::default();

            if let Some(ref base) = embedding_api_base {
                init_config.embedding.api_base = Some(base.clone());
            }
            if let Some(ref model) = embedding_model {
                init_config.embedding.model = model.clone();
            }
            if let Some(ref key) = embedding_api_key {
                if key != "BLANK" {
                    init_config.embedding.api_key = Some(key.clone());
                }
            }
            if let Some(ref url) = qdrant_url {
                init_config.qdrant.url = url.clone();
            }
            if let Some(ref prefix) = qdrant_collection_prefix {
                init_config.qdrant.collection_prefix = prefix.clone();
            }
            if chat_api_base.is_some() || chat_model.is_some() {
                let mut chat = ctx_core::config::ChatConfig::default();
                if let Some(ref base) = chat_api_base {
                    chat.api_base = Some(base.clone());
                }
                if let Some(ref model) = chat_model {
                    chat.model = model.clone();
                }
                if let Some(ref key) = chat_api_key {
                    if key != "BLANK" {
                        chat.api_key = Some(key.clone());
                    }
                }
                init_config.chat = Some(chat);
            }

            let path = output.unwrap_or_else(|| {
                home_config_path().unwrap_or_else(|| std::path::PathBuf::from("ctx.toml"))
            });

            init_config.save_to(path.clone())?;
            println!("Configuration saved to {}", path.display());
        }

        Commands::Spec { args } => {
            ctx_spec::commands::execute(args).await?;
        }

        Commands::ListPlugins => {
            println!("Discovering plugins...\n");

            // Find ctx-* binaries in PATH
            if let Ok(path_str) = std::env::var("PATH") {
                let mut found = Vec::new();

                for dir in std::env::split_paths(&path_str) {
                    if let Ok(entries) = std::fs::read_dir(&dir) {
                        for entry in entries.flatten() {
                            let name = entry.file_name();
                            let name_str = name.to_string_lossy();

                            // Look for ctx-* binaries (but not MCP servers)
                            if name_str.starts_with("ctx-")
                                && !name_str.ends_with("-mcp")
                                && !name_str.contains('.')
                            {
                                let plugin_name =
                                    name_str.strip_prefix("ctx-").unwrap_or(&name_str);
                                if !found.contains(&plugin_name.to_string()) {
                                    found.push(plugin_name.to_string());
                                }
                            }
                        }
                    }
                }

                found.sort();

                if found.is_empty() {
                    println!("No plugins found in PATH.");
                    println!("\nInstall plugins with:");
                    println!("  cargo install ctx-symbols");
                    println!("  cargo install ctx-ai");
                    println!("  cargo install ctx-git");
                    println!("  cargo install ctx-web");
                    println!("  cargo install ctx-docs");
                } else {
                    println!("Found {} plugin(s):\n", found.len());
                    for name in &found {
                        println!("  ctx-{}", name);
                    }
                    println!("\nRun 'ctx <plugin> --help' for usage information.");
                }
            }
        }

        Commands::External(args) => {
            // Delegate to external plugin: ctx foo -> ctx-foo
            if args.is_empty() {
                anyhow::bail!("No external command specified");
            }

            let plugin_name = format!("ctx-{}", &args[0]);
            let plugin_args = &args[1..];

            // Try to find and execute the plugin
            let status = std::process::Command::new(&plugin_name)
                .args(plugin_args)
                .status();

            match status {
                Ok(status) => {
                    if !status.success() {
                        std::process::exit(status.code().unwrap_or(1));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    eprintln!("error: '{}' is not a ctx command or plugin", args[0]);
                    eprintln!();
                    eprintln!("To see available commands: ctx --help");
                    eprintln!("To see installed plugins:  ctx list-plugins");
                    std::process::exit(1);
                }
                Err(e) => {
                    anyhow::bail!("Failed to run plugin '{}': {}", plugin_name, e);
                }
            }
        }
    }

    Ok(())
}

/// Validate rerank configuration and log warnings for potential issues
fn validate_rerank_config(config: &Config) {
    if config.embedding.rerank.enabled && !config.is_rerank_server_configured() {
        tracing::warn!(
            "Reranking is enabled but may not be properly configured. \
            Check embedding.rerank.api_base or embedding.api_base settings."
        );
    }
}

/// Ensure embeddings are configured, prompting the user if needed
async fn ensure_embeddings_configured(config: &mut Config) -> Result<()> {
    use async_openai::{
        config::OpenAIConfig,
        types::{CreateEmbeddingRequestArgs, EmbeddingInput},
        Client,
    };
    use dialoguer::{theme::ColorfulTheme, Input};

    if config.is_embeddings_configured() {
        return Ok(());
    }

    println!("\n⚠ Embedding API not configured.\n");
    println!("You can use any OpenAI-compatible embedding server:");
    println!("  • Ollama (http://localhost:11434/v1)");
    println!("  • vLLM (http://localhost:8000/v1)");
    println!("  • text-embeddings-inference");
    println!("  • embed-rerank");
    println!("  • LM Studio");
    println!();

    // Get API base
    let api_base: String = Input::with_theme(&ColorfulTheme::default())
        .with_prompt("Embedding API base URL")
        .default("http://localhost:11434/v1".into())
        .interact_text()?;

    // Get model name
    let model: String = Input::with_theme(&ColorfulTheme::default())
        .with_prompt("Embedding model name")
        .default("nomic-embed-text".into())
        .interact_text()?;

    // Get vector dimensions
    let vector_size: String = Input::with_theme(&ColorfulTheme::default())
        .with_prompt("Vector dimensions (768 for nomic/bge, 1536 for OpenAI)")
        .default("768".into())
        .interact_text()?;

    config.embedding.api_base = Some(api_base.clone());
    config.embedding.model = model.clone();
    config.embedding.vector_size = vector_size.parse().unwrap_or(768);
    config.embedding.api_key = Some("not-needed".into());

    // Test the connection
    println!("\nTesting embedding API connection...");

    let openai_config = OpenAIConfig::new()
        .with_api_base(&api_base)
        .with_api_key("not-needed");

    let client: Client<OpenAIConfig> = Client::with_config(openai_config);

    let request = CreateEmbeddingRequestArgs::default()
        .model(&model)
        .input(EmbeddingInput::String("test".into()))
        .build()?;

    match client.embeddings().create(request).await {
        Ok(response) => {
            let actual_dims = response
                .data
                .first()
                .map(|e| e.embedding.len())
                .unwrap_or(0);
            println!(
                "✓ Connection successful! Model returned {} dimensions.",
                actual_dims
            );

            if actual_dims > 0 && actual_dims != config.embedding.vector_size as usize {
                println!(
                    "  Note: Updating vector_size from {} to {}",
                    config.embedding.vector_size, actual_dims
                );
                config.embedding.vector_size = actual_dims as u64;
            }
        }
        Err(e) => {
            println!("✗ Connection failed: {}", e);
            println!("\nPlease ensure your embedding server is running and accessible.");
            anyhow::bail!("Failed to connect to embedding API");
        }
    }

    // Save the config
    config.save()?;

    Ok(())
}
