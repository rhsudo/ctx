//! Build script for ctx
//!
//! This script handles any compile-time setup needed for ctx.
//! Note: probe functionality is now provided via the probe-code library,
//! so binary embedding is no longer required.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
}
