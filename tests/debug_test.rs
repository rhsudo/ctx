use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use tempfile::tempdir;

/// Test that debug command appears in main help
#[test]
fn test_debug_in_main_help() {
    let mut cmd = cargo_bin_cmd!("ctx");
    cmd.arg("--help");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("debug"))
        .stdout(predicate::str::contains("Debug an issue"));
}

/// Test that debug --help shows all expected flags
#[test]
fn test_debug_help_shows_flags() {
    let mut cmd = cargo_bin_cmd!("ctx");
    cmd.arg("debug").arg("--help");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("--file"))
        .stdout(predicate::str::contains("--stdin"))
        .stdout(predicate::str::contains("--index"))
        .stdout(predicate::str::contains("--json"))
        .stdout(predicate::str::contains(
            "Read error/stack trace from a file",
        ))
        .stdout(predicate::str::contains(
            "Read error/stack trace from stdin",
        ));
}

/// Test that debug fails without chat configuration
#[test]
fn test_debug_fails_without_chat_config() {
    // Create a temp dir with an empty config file to prevent loading home config
    let dir = tempdir().unwrap();
    let config_path = dir.path().join("config.toml");
    std::fs::write(&config_path, "# Empty config\n").unwrap();

    let mut cmd = cargo_bin_cmd!("ctx");
    cmd.current_dir(dir.path())
        .env_remove("OPENAI_API_KEY")
        .env_remove("CTX_CHAT_API_BASE")
        .env_remove("CTX_CHAT_MODEL")
        .env_remove("CTX_CHAT_API_KEY")
        .arg("--config")
        .arg(&config_path)
        .arg("debug")
        .arg("test error message");

    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("chat configuration"));
}

/// Test that debug requires either description, --file, or --stdin
#[test]
fn test_debug_requires_input() {
    let mut cmd = cargo_bin_cmd!("ctx");
    cmd.arg("debug");

    // Should fail because no input provided
    cmd.assert().failure().stderr(
        predicate::str::contains("required")
            .or(predicate::str::contains("arguments"))
            .or(predicate::str::contains("DESCRIPTION")),
    );
}
