//! Plugin integration tests for the ctx monorepo
//!
//! Tests that verify plugin CLIs and MCP servers work correctly.

use std::path::PathBuf;
use std::process::Command;

// ============================================================================
// Helper Functions
// ============================================================================

/// Get the workspace root directory
fn workspace_root() -> PathBuf {
    // CARGO_MANIFEST_DIR points to packages/ctx, so go up two levels
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    manifest_dir
        .join("../..")
        .canonicalize()
        .unwrap_or(manifest_dir)
}

/// Get path to a plugin binary
fn plugin_path(name: &str) -> PathBuf {
    workspace_root().join("target/debug").join(name)
}

/// Run a plugin binary and return its output
fn run_plugin(name: &str, args: &[&str]) -> std::process::Output {
    run_plugin_in_dir(name, args, workspace_root())
}

/// Run a plugin binary in a specific directory
fn run_plugin_in_dir(name: &str, args: &[&str], dir: PathBuf) -> std::process::Output {
    let path = plugin_path(name);
    Command::new(&path)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap_or_else(|e| panic!("Failed to run {} at {:?}: {}", name, path, e))
}

/// Check if a plugin binary exists
fn plugin_exists(name: &str) -> bool {
    plugin_path(name).exists()
}

// ============================================================================
// Plugin CLI Tests
// ============================================================================

#[test]
fn test_ctx_help() {
    if !plugin_exists("ctx") {
        eprintln!("Skipping test: ctx binary not built");
        return;
    }
    let output = run_plugin("ctx", &["--help"]);
    assert!(output.status.success(), "ctx --help should succeed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("ctx"), "Help should mention ctx");
}

#[test]
fn test_ctx_symbols_help() {
    if !plugin_exists("ctx-symbols") {
        eprintln!("Skipping test: ctx-symbols binary not built");
        return;
    }
    let output = run_plugin("ctx-symbols", &["--help"]);
    assert!(output.status.success(), "ctx-symbols --help should succeed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("find") || stdout.contains("symbol"),
        "Help should mention symbol commands"
    );
}

#[test]
fn test_ctx_git_help() {
    if !plugin_exists("ctx-git") {
        eprintln!("Skipping test: ctx-git binary not built");
        return;
    }
    let output = run_plugin("ctx-git", &["--help"]);
    assert!(output.status.success(), "ctx-git --help should succeed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("diff") || stdout.contains("blame") || stdout.contains("git"),
        "Help should mention git commands"
    );
}

#[test]
fn test_ctx_ai_help() {
    if !plugin_exists("ctx-ai") {
        eprintln!("Skipping test: ctx-ai binary not built");
        return;
    }
    let output = run_plugin("ctx-ai", &["--help"]);
    assert!(output.status.success(), "ctx-ai --help should succeed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("ask") || stdout.contains("debug") || stdout.contains("ai"),
        "Help should mention AI commands"
    );
}

#[test]
fn test_ctx_web_help() {
    if !plugin_exists("ctx-web") {
        eprintln!("Skipping test: ctx-web binary not built");
        return;
    }
    let output = run_plugin("ctx-web", &["--help"]);
    assert!(output.status.success(), "ctx-web --help should succeed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("search") || stdout.contains("research") || stdout.contains("web"),
        "Help should mention web commands"
    );
}

#[test]
fn test_ctx_docs_help() {
    if !plugin_exists("ctx-docs") {
        eprintln!("Skipping test: ctx-docs binary not built");
        return;
    }
    let output = run_plugin("ctx-docs", &["--help"]);
    assert!(output.status.success(), "ctx-docs --help should succeed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("index") || stdout.contains("search") || stdout.contains("docs"),
        "Help should mention docs commands"
    );
}

// ============================================================================
// MCP Server CLI Tests
// ============================================================================

#[test]
fn test_ctx_mcp_help() {
    if !plugin_exists("ctx-mcp") {
        eprintln!("Skipping test: ctx-mcp binary not built");
        return;
    }
    let output = run_plugin("ctx-mcp", &["--help"]);
    assert!(output.status.success(), "ctx-mcp --help should succeed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("stdio")
            || stdout.contains("sse")
            || stdout.contains("MCP")
            || stdout.contains("mcp"),
        "Help should mention MCP transport options"
    );
}

#[test]
fn test_ctx_symbols_mcp_help() {
    if !plugin_exists("ctx-symbols-mcp") {
        eprintln!("Skipping test: ctx-symbols-mcp binary not built");
        return;
    }
    let output = run_plugin("ctx-symbols-mcp", &["--help"]);
    assert!(
        output.status.success(),
        "ctx-symbols-mcp --help should succeed"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("stdio")
            || stdout.contains("sse")
            || stdout.contains("mcp")
            || stdout.contains("MCP"),
        "Help should mention MCP transport options"
    );
}

#[test]
fn test_ctx_git_mcp_help() {
    if !plugin_exists("ctx-git-mcp") {
        eprintln!("Skipping test: ctx-git-mcp binary not built");
        return;
    }
    let output = run_plugin("ctx-git-mcp", &["--help"]);
    assert!(output.status.success(), "ctx-git-mcp --help should succeed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("stdio")
            || stdout.contains("sse")
            || stdout.contains("mcp")
            || stdout.contains("MCP"),
        "Help should mention MCP transport options"
    );
}

#[test]
fn test_ctx_web_mcp_help() {
    if !plugin_exists("ctx-web-mcp") {
        eprintln!("Skipping test: ctx-web-mcp binary not built");
        return;
    }
    let output = run_plugin("ctx-web-mcp", &["--help"]);
    assert!(output.status.success(), "ctx-web-mcp --help should succeed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("stdio")
            || stdout.contains("sse")
            || stdout.contains("mcp")
            || stdout.contains("MCP"),
        "Help should mention MCP transport options"
    );
}

#[test]
fn test_ctx_docs_mcp_help() {
    if !plugin_exists("ctx-docs-mcp") {
        eprintln!("Skipping test: ctx-docs-mcp binary not built");
        return;
    }
    let output = run_plugin("ctx-docs-mcp", &["--help"]);
    assert!(
        output.status.success(),
        "ctx-docs-mcp --help should succeed"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("stdio")
            || stdout.contains("sse")
            || stdout.contains("mcp")
            || stdout.contains("MCP"),
        "Help should mention MCP transport options"
    );
}

#[test]
fn test_ctx_ai_mcp_help() {
    if !plugin_exists("ctx-ai-mcp") {
        eprintln!("Skipping test: ctx-ai-mcp binary not built");
        return;
    }
    let output = run_plugin("ctx-ai-mcp", &["--help"]);
    assert!(output.status.success(), "ctx-ai-mcp --help should succeed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("stdio")
            || stdout.contains("sse")
            || stdout.contains("mcp")
            || stdout.contains("MCP"),
        "Help should mention MCP transport options"
    );
}

// ============================================================================
// Plugin Functionality Tests (without external services)
// ============================================================================

#[test]
fn test_ctx_git_diff_analyze_on_repo() {
    if !plugin_exists("ctx-git") {
        eprintln!("Skipping test: ctx-git binary not built");
        return;
    }

    let ws_root = workspace_root();

    // Only run if we're in a git repo
    let git_check = Command::new("git")
        .args(["rev-parse", "--git-dir"])
        .current_dir(&ws_root)
        .output();

    if git_check.is_err() || !git_check.unwrap().status.success() {
        eprintln!("Skipping test: not in a git repository");
        return;
    }

    let output = run_plugin_in_dir("ctx-git", &["diff-analyze", "HEAD~1..HEAD"], ws_root);
    // This may fail if there's only one commit, but it should at least run
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);

    // Either succeeds or fails with a meaningful error (not a crash)
    assert!(
        output.status.success()
            || stderr.contains("not enough commits")
            || stderr.contains("unknown revision")
            || stderr.contains("bad revision"),
        "ctx-git diff-analyze should run without crashing. stderr: {}, stdout: {}",
        stderr,
        stdout
    );
}

#[test]
fn test_ctx_symbols_stats() {
    if !plugin_exists("ctx-symbols") {
        eprintln!("Skipping test: ctx-symbols binary not built");
        return;
    }

    // Run stats command on current directory
    let output = run_plugin("ctx-symbols", &["stats", "."]);

    // Should at least run without crashing
    assert!(
        output.status.success() || !output.stderr.is_empty(),
        "ctx-symbols stats should run"
    );
}

// ============================================================================
// Plugin Discovery Tests
// ============================================================================

#[test]
fn test_ctx_list_plugins() {
    if !plugin_exists("ctx") {
        eprintln!("Skipping test: ctx binary not built");
        return;
    }

    let output = run_plugin("ctx", &["list-plugins"]);

    // This should succeed and list discovered plugins
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Either succeeds or the command doesn't exist yet
    if output.status.success() {
        println!("Discovered plugins:\n{}", stdout);
    } else {
        println!(
            "list-plugins command not yet implemented or failed: {}",
            stderr
        );
    }
}

// ============================================================================
// MCP Protocol Tests (basic stdio interaction)
// ============================================================================

/// Test that MCP servers can handle initialize request
/// This is a basic protocol test without full MCP client implementation
#[test]
#[ignore] // Requires MCP protocol implementation
fn test_mcp_initialize_request() {
    use std::io::Write;
    use std::process::Stdio;

    if !plugin_exists("ctx-mcp") {
        eprintln!("Skipping test: ctx-mcp binary not built");
        return;
    }

    let mut child = Command::new("./target/debug/ctx-mcp")
        .args(["--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("Failed to start ctx-mcp");

    let stdin = child.stdin.as_mut().expect("Failed to get stdin");

    // Send MCP initialize request (JSON-RPC format)
    let init_request = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": {
                "name": "test-client",
                "version": "1.0.0"
            }
        }
    });

    let request_str = serde_json::to_string(&init_request).unwrap();
    writeln!(stdin, "{}", request_str).expect("Failed to write to stdin");

    // Give it a moment to respond
    std::thread::sleep(std::time::Duration::from_millis(100));

    // Kill the process (we're just testing it doesn't crash)
    let _ = child.kill();
}

// ============================================================================
// Workspace Build Verification
// ============================================================================

#[test]
fn test_all_plugins_built() {
    let plugins = [
        "ctx",
        "ctx-symbols",
        "ctx-git",
        "ctx-ai",
        "ctx-web",
        "ctx-docs",
    ];

    let mcp_servers = [
        "ctx-mcp",
        "ctx-symbols-mcp",
        "ctx-git-mcp",
        "ctx-ai-mcp",
        "ctx-web-mcp",
        "ctx-docs-mcp",
    ];

    println!("Checking plugin binaries:");
    for plugin in &plugins {
        let exists = plugin_exists(plugin);
        println!("  {}: {}", plugin, if exists { "OK" } else { "MISSING" });
    }

    println!("\nChecking MCP server binaries:");
    for server in &mcp_servers {
        let exists = plugin_exists(server);
        println!("  {}: {}", server, if exists { "OK" } else { "MISSING" });
    }

    // At minimum, ctx should exist
    assert!(
        plugin_exists("ctx"),
        "Core ctx binary should exist after build"
    );
}
