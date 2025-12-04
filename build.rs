//! Build script for embedding the probe binary
//!
//! This script handles embedding the probe binary at compile time for
//! hybrid search functionality. The probe binary provides fast lexical
//! search (BM25) and AST pattern matching capabilities.
//!
//! To build with probe embedded:
//!   1. Run `make probe-fetch` to download/locate probe binary
//!   2. Run `cargo build --release` or `make release`
//!
//! If PROBE_BINARY_PATH is not set, the feature will be disabled gracefully.

use std::env;
use std::path::Path;

fn main() {
    // Re-run if probe binary path changes
    println!("cargo:rerun-if-env-changed=PROBE_BINARY_PATH");
    println!("cargo:rerun-if-changed=build.rs");

    // Check for probe binary path
    let probe_path = env::var("PROBE_BINARY_PATH").ok();

    if let Some(ref path) = probe_path {
        let path = Path::new(path);
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
            println!("cargo:rustc-cfg=feature=\"probe_embedded\"");
            println!(
                "cargo:rustc-env=PROBE_BINARY_PATH={}",
                path.canonicalize().unwrap().display()
            );
            eprintln!("build.rs: Embedding probe binary from {}", path.display());
        } else {
            eprintln!(
                "build.rs: Warning: PROBE_BINARY_PATH set but file not found: {}",
                path.display()
            );
            eprintln!("build.rs: Probe features will be disabled");
        }
    } else {
        // Try to find probe in PATH
        if let Ok(output) = std::process::Command::new("which").arg("probe").output() {
            if output.status.success() {
                let probe_in_path = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !probe_in_path.is_empty() && Path::new(&probe_in_path).exists() {
                    println!("cargo:rustc-cfg=feature=\"probe_embedded\"");
                    println!("cargo:rustc-env=PROBE_BINARY_PATH={}", probe_in_path);
                    eprintln!("build.rs: Found probe in PATH: {}", probe_in_path);
                    return;
                }
            }
        }

        eprintln!("build.rs: PROBE_BINARY_PATH not set and probe not found in PATH");
        eprintln!("build.rs: Run `make probe-fetch` to enable probe features");
        eprintln!("build.rs: Building without probe support (hybrid search disabled)");
    }
}
