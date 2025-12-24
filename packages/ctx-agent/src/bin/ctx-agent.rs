//! ctx-agent: AI agent for autonomous code modifications
//!
//! # Usage
//!
//! ```bash
//! # Run agent on a file with an instruction
//! ctx-agent run src/main.rs --instruction "refactor to async"
//!
//! # Run agent with validation
//! ctx-agent run src/main.rs --instruction "add error handling" --validate
//!
//! # Watch for @ai comments
//! ctx-agent watch src/
//! ```

use anyhow::Result;
use clap::{Parser, Subcommand};
use colored::Colorize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use ctx_agent::{Agent, AgentConfig, AgentWatcher, AgentWatchEvent, CommentParser, OpenAIBackend, ProcessingConfig, ProcessingTracker, TodoStorage, TodoStatus};
use ctx_core::config::Config;

#[derive(Parser)]
#[command(name = "ctx-agent")]
#[command(about = "AI agent for autonomous code modifications using MCP tools")]
#[command(version)]
struct Cli {
    /// Path to configuration file
    #[arg(short, long, global = true)]
    config: Option<PathBuf>,

    /// Enable verbose output
    #[arg(short, long, global = true)]
    verbose: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Run the agent on a file with an instruction
    Run {
        /// Path to the file to modify
        file: PathBuf,

        /// Instruction for the agent
        #[arg(short, long)]
        instruction: String,

        /// Validate changes before applying (runs cargo check, cargo fmt for Rust)
        #[arg(long)]
        validate: bool,

        /// Root directory for the project (defaults to current directory)
        #[arg(short, long)]
        root: Option<PathBuf>,
    },

    /// Process @ai comments in a file
    Process {
        /// Path to the file to process
        file: PathBuf,

        /// Root directory for the project (defaults to current directory)
        #[arg(short, long)]
        root: Option<PathBuf>,
    },

    /// Watch a directory for @ai comments
    Watch {
        /// Path to the directory to watch
        path: PathBuf,

        /// Debounce time in milliseconds (default: 500)
        #[arg(long, default_value = "500")]
        debounce: u64,

        /// Process files with @ai comments immediately on startup
        #[arg(long)]
        process_existing: bool,
    },

    /// Scan a directory for files with @ai comments
    Scan {
        /// Path to scan
        path: PathBuf,

        /// Show content of @ai comments
        #[arg(long)]
        show_content: bool,
    },

    /// Manage agent todos
    Todos {
        #[command(subcommand)]
        action: TodoActions,
    },

    /// Manage processing workflow state
    Processing {
        #[command(subcommand)]
        action: ProcessingActions,
    },

    /// Run an agent with a natural language instruction (autonomous mode)
    Script {
        /// Natural language instruction for the agent
        instruction: String,

        /// Validate changes before applying (runs cargo check, cargo fmt for Rust)
        #[arg(long)]
        validate: bool,

        /// Preview changes without applying them (dry run)
        #[arg(long)]
        dry_run: bool,

        /// Maximum number of iterations (default: 20)
        #[arg(long)]
        max_iterations: Option<usize>,

        /// Root directory for the project (defaults to current directory)
        #[arg(short, long)]
        root: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum TodoActions {
    /// List all todos
    List {
        /// Filter by status (pending, in_progress, completed)
        #[arg(short, long)]
        status: Option<String>,

        /// Root directory for todo storage (defaults to current directory)
        #[arg(short, long)]
        root: Option<PathBuf>,
    },

    /// Mark a todo as completed
    Complete {
        /// ID of the todo to complete
        id: String,

        /// Root directory for todo storage (defaults to current directory)
        #[arg(short, long)]
        root: Option<PathBuf>,
    },

    /// Create a new todo
    Create {
        /// Content of the todo
        content: String,

        /// Root directory for todo storage (defaults to current directory)
        #[arg(short, long)]
        root: Option<PathBuf>,
    },

    /// Delete a todo
    Delete {
        /// ID of the todo to delete
        id: String,

        /// Root directory for todo storage (defaults to current directory)
        #[arg(short, long)]
        root: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum ProcessingActions {
    /// Show the current processing state
    Show {
        /// Root directory for processing file (defaults to current directory)
        #[arg(short, long)]
        root: Option<PathBuf>,
    },

    /// Archive the current processing file to .ai/
    Archive {
        /// Root directory for processing file (defaults to current directory)
        #[arg(short, long)]
        root: Option<PathBuf>,
    },

    /// Clear the processing file without archiving
    Clear {
        /// Root directory for processing file (defaults to current directory)
        #[arg(short, long)]
        root: Option<PathBuf>,
    },
}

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
    let ctx_config = Config::load(cli.config.as_deref())?;

    match cli.command {
        Commands::Run {
            file,
            instruction,
            validate,
            root,
        } => {
            run_on_file(&ctx_config, &file, &instruction, validate, root).await?;
        }
        Commands::Process { file, root } => {
            process_file(&ctx_config, &file, root).await?;
        }
        Commands::Watch {
            path,
            debounce,
            process_existing,
        } => {
            watch_directory(&ctx_config, &path, debounce, process_existing).await?;
        }
        Commands::Scan { path, show_content } => {
            scan_directory(&path, show_content)?;
        }
        Commands::Todos { action } => {
            handle_todos(action).await?;
        }
        Commands::Processing { action } => {
            handle_processing(&ctx_config, action).await?;
        }
        Commands::Script {
            instruction,
            validate,
            dry_run,
            max_iterations,
            root,
        } => {
            run_script(&ctx_config, &instruction, validate, dry_run, max_iterations, root).await?;
        }
    }

    Ok(())
}

async fn handle_todos(action: TodoActions) -> Result<()> {
    let root = match &action {
        TodoActions::List { root, .. } => root.clone(),
        TodoActions::Complete { root, .. } => root.clone(),
        TodoActions::Create { root, .. } => root.clone(),
        TodoActions::Delete { root, .. } => root.clone(),
    };

    let root_path = root.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let storage = TodoStorage::new(&root_path);

    match action {
        TodoActions::List { status, .. } => {
            let todos = if let Some(status_str) = status {
                let status: TodoStatus = status_str.parse()?;
                storage.list_by_status(status).await?
            } else {
                storage.list().await?
            };

            if todos.is_empty() {
                println!("{}", "No todos found".dimmed());
                return Ok(());
            }

            println!("{}", "Todos:".blue().bold());
            for todo in todos {
                let status_icon = match todo.status {
                    TodoStatus::Pending => "○".yellow(),
                    TodoStatus::InProgress => "◐".blue(),
                    TodoStatus::Completed => "●".green(),
                };

                println!(
                    "  {} {} {}",
                    status_icon,
                    format!("[{}]", todo.id).dimmed(),
                    todo.content
                );

                if let Some(ref path) = todo.file_path {
                    let location = if let Some(line) = todo.line_number {
                        format!("{}:{}", path, line)
                    } else {
                        path.clone()
                    };
                    println!("      {}", location.dimmed());
                }
            }
        }

        TodoActions::Complete { id, .. } => {
            let todo = storage.complete(&id).await?;
            println!(
                "{} {}",
                "✓ Completed:".green().bold(),
                todo.content
            );
        }

        TodoActions::Create { content, .. } => {
            let todo = storage.create(&content).await?;
            println!(
                "{} {}",
                format!("[{}]", todo.id).dimmed(),
                todo.content
            );
            println!("{}", "Todo created".green());
        }

        TodoActions::Delete { id, .. } => {
            if storage.delete(&id).await? {
                println!("{} {}", "✓ Deleted todo".green().bold(), id);
            } else {
                println!("{} {}", "Todo not found:".red(), id);
            }
        }
    }

    Ok(())
}

async fn run_on_file(
    ctx_config: &Config,
    file: &Path,
    instruction: &str,
    validate: bool,
    root: Option<PathBuf>,
) -> Result<()> {
    let file_path = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());

    println!(
        "{} {} on {}",
        "Running agent".blue().bold(),
        if validate { "(with validation)" } else { "" },
        file_path.display()
    );
    println!("{} {}\n", "Instruction:".dimmed(), instruction);

    // Build agent config
    let mut agent_config = AgentConfig::from_ctx_config(ctx_config);
    if let Some(r) = root {
        agent_config.root_dir = Some(r);
    } else {
        agent_config.root_dir = file_path.parent().map(|p| p.to_path_buf());
    }

    // Use chat config for agent if available
    if let Some(ref chat) = ctx_config.chat {
        agent_config.model = chat.model.clone();
        agent_config.base_url = chat.api_base.clone();
        agent_config.api_key = chat.api_key.clone();
    }

    let backend = OpenAIBackend::new(&agent_config)?;
    let agent = Agent::new(backend, agent_config.clone());

    // Show processing status if enabled
    if agent_config.processing.enabled {
        let root_dir = agent_config.root_dir.clone().unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let processing_path = root_dir.join(&agent_config.processing.file_path);
        println!(
            "{} {}",
            "Processing:".dimmed(),
            processing_path.display()
        );
    }

    let result = if validate {
        agent
            .run_on_file_with_validation(file_path.to_str().unwrap(), instruction)
            .await?
    } else {
        agent
            .run_on_file(file_path.to_str().unwrap(), instruction)
            .await?
    };

    // Print results
    if result.success {
        println!("{}", "✓ Agent completed successfully".green().bold());
    } else {
        println!("{}", "✗ Agent failed".red().bold());
    }

    println!("Tool calls: {}", result.tool_calls);

    if !result.modified_files.is_empty() {
        println!("Modified files:");
        for f in &result.modified_files {
            println!("  - {}", f.display());
        }
    }

    if let Some(ref validation) = result.validation {
        println!("\n{}", "Validation:".blue());
        println!("{}", validation.summary());
    }

    if !result.response.is_empty() {
        println!("\n{}", "Agent response:".dimmed());
        println!("{}", result.response);
    }

    // Show archive location if processing was archived
    if agent_config.processing.enabled && agent_config.processing.auto_archive {
        let root_dir = agent_config.root_dir.unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let archive_dir = root_dir.join(&agent_config.processing.archive_dir);
        if archive_dir.exists() {
            println!(
                "\n{} {}",
                "Processing archived to:".dimmed(),
                archive_dir.display()
            );
        }
    }

    Ok(())
}

async fn process_file(ctx_config: &Config, file: &Path, root: Option<PathBuf>) -> Result<()> {
    let file_path = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());

    println!(
        "{} {}",
        "Processing @ai comments in".blue().bold(),
        file_path.display()
    );

    // Build agent config
    let mut agent_config = AgentConfig::from_ctx_config(ctx_config);
    if let Some(r) = root {
        agent_config.root_dir = Some(r);
    } else {
        agent_config.root_dir = file_path.parent().map(|p| p.to_path_buf());
    }

    // Use chat config for agent if available
    if let Some(ref chat) = ctx_config.chat {
        agent_config.model = chat.model.clone();
        agent_config.base_url = chat.api_base.clone();
        agent_config.api_key = chat.api_key.clone();
    }

    let backend = OpenAIBackend::new(&agent_config)?;
    let agent = Agent::new(backend, agent_config.clone());

    // Show processing status if enabled
    if agent_config.processing.enabled {
        let root_dir = agent_config.root_dir.clone().unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let processing_path = root_dir.join(&agent_config.processing.file_path);
        println!(
            "{} {}",
            "Processing:".dimmed(),
            processing_path.display()
        );
    }

    let result = agent
        .process_ai_comments(file_path.to_str().unwrap())
        .await?;

    if result.success {
        println!("{}", "✓ Processing completed".green().bold());
    } else {
        println!("{}", "✗ Processing failed".red().bold());
    }

    if !result.response.is_empty() && result.response != "No @ai comments found" {
        println!("{}", result.response);
    }

    // Show archive location if processing was archived
    if agent_config.processing.enabled && agent_config.processing.auto_archive {
        let root_dir = agent_config.root_dir.unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let archive_dir = root_dir.join(&agent_config.processing.archive_dir);
        if archive_dir.exists() {
            println!(
                "\n{} {}",
                "Processing archived to:".dimmed(),
                archive_dir.display()
            );
        }
    }

    Ok(())
}

async fn watch_directory(
    ctx_config: &Config,
    path: &Path,
    debounce: u64,
    process_existing: bool,
) -> Result<()> {
    let root = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());

    println!(
        "{} {}",
        "Watching for @ai comments in".blue().bold(),
        root.display()
    );

    // Set up graceful shutdown
    let running = Arc::new(AtomicBool::new(true));
    let r = running.clone();

    ctrlc::set_handler(move || {
        println!("\n\n{}", "⏹ Shutting down watcher...".yellow());
        r.store(false, Ordering::SeqCst);
    })
    .expect("Error setting Ctrl-C handler");

    // Build agent config
    let mut agent_config = AgentConfig::from_ctx_config(ctx_config);
    agent_config.root_dir = Some(root.clone());

    if let Some(ref chat) = ctx_config.chat {
        agent_config.model = chat.model.clone();
        agent_config.base_url = chat.api_base.clone();
        agent_config.api_key = chat.api_key.clone();
    }

    // Process existing files if requested
    if process_existing {
        println!("{}", "Scanning for existing @ai comments...".dimmed());
        scan_and_process(&root, &agent_config).await?;
    }

    // Start watching
    let watcher = AgentWatcher::new(root.clone(), debounce);
    let (_debouncer, rx) = watcher.watch()?;

    println!("{}", "👀 Watching for changes... (Ctrl+C to stop)\n".green());

    while running.load(Ordering::SeqCst) {
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(event) => match event {
                AgentWatchEvent::FileWithAiComments(path) => {
                    println!(
                        "\n{} {}",
                        "📝 Found @ai comments in".blue(),
                        path.display()
                    );

                    // Process the file
                    let backend = OpenAIBackend::new(&agent_config)?;
                    let agent = Agent::new(backend, agent_config.clone());

                    match agent
                        .process_ai_comments(path.to_str().unwrap())
                        .await
                    {
                        Ok(result) => {
                            if result.success {
                                println!("   {}", "✓ Processed successfully".green());
                            } else {
                                println!("   {}", "✗ Processing failed".red());
                            }
                        }
                        Err(e) => {
                            println!("   {} {}", "✗ Error:".red(), e);
                        }
                    }
                }
                AgentWatchEvent::FileDeleted(path) => {
                    println!(
                        "{} {}",
                        "🗑 Deleted:".dimmed(),
                        path.display()
                    );
                }
            },
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                tracing::warn!("Watcher channel disconnected");
                break;
            }
        }
    }

    println!("Watcher stopped.");
    Ok(())
}

fn scan_directory(path: &Path, show_content: bool) -> Result<()> {
    let root = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let parser = CommentParser::new();

    println!(
        "{} {}",
        "Scanning for @ai comments in".blue().bold(),
        root.display()
    );

    let mut found_count = 0;

    for entry in walkdir::WalkDir::new(&root)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
    {
        let path = entry.path();

        // Skip common ignore patterns
        let path_str = path.to_string_lossy();
        if path_str.contains("/target/")
            || path_str.contains("/node_modules/")
            || path_str.contains("/.git/")
        {
            continue;
        }

        // Try to read the file
        if let Ok(content) = std::fs::read_to_string(path) {
            let comments = parser.parse_file(&content);
            if !comments.is_empty() {
                found_count += comments.len();
                let rel_path = path.strip_prefix(&root).unwrap_or(path);
                println!("\n{}", rel_path.display().to_string().green());

                for comment in &comments {
                    if show_content {
                        println!(
                            "  {}:{} {}",
                            comment.line_number,
                            ":".dimmed(),
                            comment.instruction
                        );
                    } else {
                        println!("  Line {}: @ai ...", comment.line_number);
                    }
                }
            }
        }
    }

    println!("\n{} {} @ai comment(s)", "Found".bold(), found_count);

    Ok(())
}

async fn scan_and_process(root: &PathBuf, agent_config: &AgentConfig) -> Result<()> {
    let parser = CommentParser::new();
    let mut files_to_process = Vec::new();

    // Collect files with @ai comments
    for entry in walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
    {
        let path = entry.path();
        let path_str = path.to_string_lossy();

        if path_str.contains("/target/")
            || path_str.contains("/node_modules/")
            || path_str.contains("/.git/")
        {
            continue;
        }

        if let Ok(content) = std::fs::read_to_string(path) {
            if parser.has_ai_comments(&content) {
                files_to_process.push(path.to_path_buf());
            }
        }
    }

    if files_to_process.is_empty() {
        println!("  No files with @ai comments found");
        return Ok(());
    }

    println!("  Found {} file(s) with @ai comments\n", files_to_process.len());

    for path in files_to_process {
        println!("  Processing: {}", path.display());

        let backend = OpenAIBackend::new(agent_config)?;
        let agent = Agent::new(backend, agent_config.clone());

        match agent.process_ai_comments(path.to_str().unwrap()).await {
            Ok(result) => {
                if result.success {
                    println!("    {}", "✓ Done".green());
                } else {
                    println!("    {}", "✗ Failed".red());
                }
            }
            Err(e) => {
                println!("    {} {}", "✗ Error:".red(), e);
            }
        }
    }

    Ok(())
}

async fn handle_processing(ctx_config: &Config, action: ProcessingActions) -> Result<()> {
    let root = match &action {
        ProcessingActions::Show { root } => root.clone(),
        ProcessingActions::Archive { root } => root.clone(),
        ProcessingActions::Clear { root } => root.clone(),
    };

    let root_path = root.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    // Build processing config from ctx config
    let processing_config = ProcessingConfig {
        enabled: ctx_config.agent.processing.enabled,
        file_path: PathBuf::from(&ctx_config.agent.processing.file_path),
        archive_dir: PathBuf::from(&ctx_config.agent.processing.archive_dir),
        auto_archive: ctx_config.agent.processing.auto_archive,
    };

    let mut tracker = ProcessingTracker::new(&root_path, processing_config);
    let file_path = tracker.file_path();

    match action {
        ProcessingActions::Show { .. } => {
            if file_path.exists() {
                let content = tokio::fs::read_to_string(&file_path).await?;
                println!("{}", content);
            } else {
                println!("{}", "No active processing state".dimmed());
                println!(
                    "{}",
                    format!("  (would be at {})", file_path.display()).dimmed()
                );
            }
        }

        ProcessingActions::Archive { .. } => {
            if !file_path.exists() {
                println!("{}", "No active processing state to archive".yellow());
                return Ok(());
            }

            // Load existing state (simplified - just check existence and archive)
            tracker.load().await?;
            if let Some(archive_path) = tracker.archive().await? {
                println!("{} {}", "✓ Archived to:".green().bold(), archive_path.display());
            } else {
                println!("{}", "No processing file to archive".yellow());
            }
        }

        ProcessingActions::Clear { .. } => {
            if tracker.clear().await? {
                println!("{}", "✓ Processing file cleared".green().bold());
            } else {
                println!("{}", "No processing file to clear".yellow());
            }
        }
    }

    Ok(())
}

async fn run_script(
    ctx_config: &Config,
    instruction: &str,
    validate: bool,
    dry_run: bool,
    max_iterations: Option<usize>,
    root: Option<PathBuf>,
) -> Result<()> {
    let root_dir = root.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let root_path = root_dir.canonicalize().unwrap_or(root_dir);

    // Build mode description
    let mode = if dry_run {
        "(dry-run)".dimmed()
    } else if validate {
        "(with validation)".dimmed()
    } else {
        "".dimmed()
    };

    println!(
        "{} {}",
        "Running agent script".blue().bold(),
        mode
    );
    println!("{} {}", "Root:".dimmed(), root_path.display());
    println!("{} {}\n", "Instruction:".dimmed(), instruction);

    // Build agent config
    let mut agent_config = AgentConfig::from_ctx_config(ctx_config);
    agent_config.root_dir = Some(root_path.clone());

    // Override max_iterations if specified
    if let Some(max) = max_iterations {
        agent_config.max_iterations = max;
    }

    // Use chat config for agent if available
    if let Some(ref chat) = ctx_config.chat {
        agent_config.model = chat.model.clone();
        agent_config.base_url = chat.api_base.clone();
        agent_config.api_key = chat.api_key.clone();
    }

    let backend = OpenAIBackend::new(&agent_config)?;
    let agent = Agent::new(backend, agent_config.clone());

    // Show processing status if enabled
    if agent_config.processing.enabled {
        let processing_path = root_path.join(&agent_config.processing.file_path);
        println!(
            "{} {}",
            "Processing:".dimmed(),
            processing_path.display()
        );
    }

    // Run the appropriate mode
    let result = if dry_run {
        agent.run_script_dry_run(instruction).await?
    } else if validate {
        agent.run_script_with_validation(instruction).await?
    } else {
        agent.run_script(instruction).await?
    };

    // Print results
    if result.success {
        println!("{}", "✓ Agent completed successfully".green().bold());
    } else {
        println!("{}", "✗ Agent failed".red().bold());
    }

    println!("Tool calls: {}", result.tool_calls);

    if !result.modified_files.is_empty() {
        println!("\n{}", "Modified files:".blue());
        for f in &result.modified_files {
            println!("  - {}", f.display());
        }
    }

    if let Some(ref validation) = result.validation {
        println!("\n{}", "Validation:".blue());
        println!("{}", validation.summary());
    }

    if !result.response.is_empty() {
        println!("\n{}", "Agent response:".dimmed());
        println!("{}", result.response);
    }

    // Show archive location if processing was archived
    if agent_config.processing.enabled && agent_config.processing.auto_archive {
        let archive_dir = root_path.join(&agent_config.processing.archive_dir);
        if archive_dir.exists() {
            println!(
                "\n{} {}",
                "Processing archived to:".dimmed(),
                archive_dir.display()
            );
        }
    }

    Ok(())
}
