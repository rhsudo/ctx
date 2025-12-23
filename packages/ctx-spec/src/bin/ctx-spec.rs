//! ctx-spec CLI - OpenSpec plugin for spec-driven development workflows.
//!
//! This binary can be invoked directly as `ctx-spec <command>` or via
//! plugin delegation from the core `ctx` binary as `ctx spec <command>`.

use clap::Parser;
use ctx_spec::cli::SpecArgs;
use ctx_spec::commands;

#[tokio::main]
async fn main() {
    let args = SpecArgs::parse();

    if let Err(e) = commands::execute(args).await {
        eprintln!("Error: {:#}", e);
        std::process::exit(1);
    }
}
