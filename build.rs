//! Build script for embedding the probe binary
//!
//! This script handles embedding the probe binary at compile time for
//! hybrid search functionality. The probe binary provides fast lexical
//! search (BM25) and AST pattern matching capabilities.
//!
//! Probe is required for building. To build:
//!   1. Install probe: `make probe-fetch` or set PROBE_BINARY_PATH
//!   2. Run `cargo build --release` or `make release`

use std::env;
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-env-changed=PROBE_BINARY_PATH");
    println!("cargo:rerun-if-changed=build.rs");

    // Check for probe binary path from environment variable
    if let Ok(path) = env::var("PROBE_BINARY_PATH") {
        let path = Path::new(&path);
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
            println!("cargo:rustc-cfg=feature=\"probe_embedded\"");
            println!(
                "cargo:rustc-env=PROBE_BINARY_PATH={}",
                path.canonicalize().unwrap().display()
            );
            eprintln!("build.rs: Embedding probe binary from {}", path.display());
            return;
        } else {
            panic!(
                "build.rs: PROBE_BINARY_PATH set but file not found: {}",
                path.display()
            );
        }
    }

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

    panic!(
        "build.rs: probe binary not found!\n\
         \n\
         Probe is required for building indexer.\n\
         \n\
         To install probe:\n\
         \n\
         Install probe via official script:\n\
             curl -fsSL https://raw.githubusercontent.com/buger/probe/main/install.sh | bash\n\
         \n\
         Or set PROBE_BINARY_PATH environment variable to the probe binary location."
    );
}
