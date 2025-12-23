//! Utility functions for spec operations.

mod discovery;
mod fs;
pub mod interactive;

pub use discovery::{
    discover_changes, discover_specs, find_change, find_item, find_openspec_root, find_spec,
    DiscoveredItem, ItemType,
};
pub use fs::{read_file, write_file};
pub use interactive::{AiTool, ToolSelector};
