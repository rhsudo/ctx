use assert_cmd::Command;
use predicates::prelude::*;
use tempfile::tempdir;

/// Test that debug command appears in main help
#[test]
fn test_debug_in_main_help() {
    let mut cmd = Command::cargo_bin("indexer").unwrap();
    cmd.arg("--help");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("debug"))
        .stdout(predicate::str::contains("Debug an issue"));
}

/// Test that debug --help shows all expected flags
#[test]
fn test_debug_help_shows_flags() {
    let mut cmd = Command::cargo_bin("indexer").unwrap();
    cmd.arg("debug").arg("--help");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("--file"))
        .stdout(predicate::str::contains("--stdin"))
        .stdout(predicate::str::contains("--index"))
        .stdout(predicate::str::contains("--json"))
        .stdout(predicate::str::contains("Read error/stack trace from a file"))
        .stdout(predicate::str::contains("Read error/stack trace from stdin"));
}

/// Test that debug fails without chat configuration
#[test]
fn test_debug_fails_without_chat_config() {
    // Run in temp dir to avoid picking up local config
    let dir = tempdir().unwrap();

    let mut cmd = Command::cargo_bin("indexer").unwrap();
    cmd.current_dir(dir.path())
        .env_remove("OPENAI_API_KEY")
        .env_remove("INDEXER_CHAT_API_BASE")
        .env_remove("INDEXER_CHAT_MODEL")
        .env_remove("INDEXER_CHAT_API_KEY")
        .arg("debug")
        .arg("test error message");

    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("chat configuration"));
}

/// Test that debug requires either description, --file, or --stdin
#[test]
fn test_debug_requires_input() {
    let mut cmd = Command::cargo_bin("indexer").unwrap();
    cmd.arg("debug");

    // Should fail because no input provided
    cmd.assert().failure().stderr(
        predicate::str::contains("required")
            .or(predicate::str::contains("arguments"))
            .or(predicate::str::contains("DESCRIPTION")),
    );
}

