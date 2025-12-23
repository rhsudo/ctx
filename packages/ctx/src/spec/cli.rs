//! CLI definitions for the spec subcommand.

use clap::{Parser, Subcommand};
use std::path::PathBuf;

/// Arguments for the spec subcommand.
#[derive(Parser, Debug)]
#[command(name = "spec")]
#[command(about = "OpenSpec functionality for spec-driven development workflows")]
pub struct SpecArgs {
    /// Output as JSON instead of formatted text
    #[arg(long, global = true)]
    pub json: bool,

    /// Disable colored output
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Skip interactive prompts (use defaults or error)
    #[arg(long, global = true)]
    pub no_interactive: bool,

    #[command(subcommand)]
    pub command: SpecCommand,
}

#[derive(Subcommand, Debug)]
pub enum SpecCommand {
    /// Initialize OpenSpec directory structure
    Init {
        /// Path to initialize (defaults to current directory)
        #[arg(default_value = ".")]
        path: PathBuf,

        /// AI tools to configure (comma-separated: claude-code,copilot,codex)
        #[arg(long)]
        tools: Option<String>,
    },

    /// Update AI tool instruction files
    Update {
        /// Path to openspec directory (defaults to current directory)
        #[arg(default_value = ".")]
        path: PathBuf,
    },

    /// List changes or specs
    List {
        /// List specs instead of changes
        #[arg(long)]
        specs: bool,

        /// Include archived changes
        #[arg(long)]
        archive: bool,

        /// Path to openspec directory (defaults to current directory)
        #[arg(default_value = ".")]
        path: PathBuf,
    },

    /// Show details of a change or spec
    Show {
        /// Name of the change or spec to show
        name: String,

        /// Force interpretation as a spec
        #[arg(long = "type", value_name = "TYPE")]
        item_type: Option<String>,

        /// Show only delta information (for changes)
        #[arg(long)]
        deltas_only: bool,

        /// Show only requirements (for specs)
        #[arg(long)]
        requirements: bool,

        /// Path to openspec directory (defaults to current directory)
        #[arg(default_value = ".")]
        path: PathBuf,
    },

    /// Validate changes or specs
    Validate {
        /// Name of the change or spec to validate (omit for --all)
        name: Option<String>,

        /// Validate all changes
        #[arg(long)]
        all: bool,

        /// Validate only changes (with --all)
        #[arg(long)]
        changes: bool,

        /// Validate only specs (with --all)
        #[arg(long)]
        specs: bool,

        /// Enable strict validation mode
        #[arg(long)]
        strict: bool,

        /// Path to openspec directory (defaults to current directory)
        #[arg(default_value = ".")]
        path: PathBuf,
    },

    /// Archive a completed change
    Archive {
        /// Name of the change to archive
        name: String,

        /// Skip merging deltas into specs
        #[arg(long)]
        skip_specs: bool,

        /// Skip confirmation prompts
        #[arg(long, short)]
        yes: bool,

        /// Path to openspec directory (defaults to current directory)
        #[arg(default_value = ".")]
        path: PathBuf,
    },
}
