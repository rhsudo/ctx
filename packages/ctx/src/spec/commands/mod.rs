//! Command implementations for the spec subcommand.

mod archive;
mod init;
mod list;
mod show;
mod update;
mod validate;

pub use archive::archive;
pub use init::init;
pub use list::list;
pub use show::show;
pub use update::update;
pub use validate::validate;

use crate::spec::cli::{SpecArgs, SpecCommand};
use anyhow::Result;

/// Execute a spec command.
pub async fn execute(args: SpecArgs) -> Result<()> {
    // Handle --no-color
    if args.no_color {
        colored::control::set_override(false);
    }

    match args.command {
        SpecCommand::Init { path, tools } => {
            init(&path, tools.as_deref(), args.no_interactive).await
        }
        SpecCommand::Update { path } => update(&path, args.json).await,
        SpecCommand::List {
            specs,
            archive,
            path,
        } => list(&path, specs, archive, args.json).await,
        SpecCommand::Show {
            name,
            item_type,
            deltas_only,
            requirements,
            path,
        } => show(&path, &name, item_type.as_deref(), deltas_only, requirements, args.json).await,
        SpecCommand::Validate {
            name,
            all,
            changes,
            specs,
            strict,
            path,
        } => validate(&path, name.as_deref(), all, changes, specs, strict, args.json).await,
        SpecCommand::Archive {
            name,
            skip_specs,
            yes,
            path,
        } => archive(&path, &name, skip_specs, yes || args.no_interactive, args.json).await,
    }
}
