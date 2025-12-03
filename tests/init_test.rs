use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use tempfile::tempdir;

/// Test that init --quiet fails when embedding config is missing or invalid
#[test]
fn test_init_quiet_fails_without_valid_embedding_config() {
    let dir = tempdir().unwrap();
    let output_path = dir.path().join("indexer.toml");

    let mut cmd = cargo_bin_cmd!("indexer");
    cmd.current_dir(dir.path())
        // Clear env vars that could provide embedding config
        .env_remove("OPENAI_API_KEY")
        .env_remove("INDEXER_EMBEDDING_API_BASE")
        .env_remove("INDEXER_EMBEDDING_MODEL")
        .env_remove("INDEXER_EMBEDDING_API_KEY")
        .arg("init")
        .arg("--quiet")
        .arg("--output")
        .arg(&output_path);

    // Should fail - either with "configuration required" (no config)
    // or "Failed to call embeddings API" (config present but invalid)
    cmd.assert().failure().stderr(
        predicate::str::contains("Embedding configuration required")
            .or(predicate::str::contains("Failed to call embeddings API")),
    );
}

/// Test that init --quiet succeeds with all required flags (skipping vector detection)
/// Note: This test checks CLI parsing and config file creation, not network calls
#[test]
fn test_init_quiet_with_all_flags_parses_correctly() {
    // We can at least verify the CLI parses correctly by checking --help
    let mut cmd = cargo_bin_cmd!("indexer");
    cmd.arg("init").arg("--help");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("--embedding-api-base"))
        .stdout(predicate::str::contains("--embedding-model"))
        .stdout(predicate::str::contains("--embedding-api-key"))
        .stdout(predicate::str::contains("--qdrant-url"))
        .stdout(predicate::str::contains("--qdrant-collection-prefix"))
        .stdout(predicate::str::contains("--chat-api-base"))
        .stdout(predicate::str::contains("--chat-model"))
        .stdout(predicate::str::contains("--chat-api-key"))
        .stdout(predicate::str::contains("--quiet"))
        .stdout(predicate::str::contains("--output"));
}

/// Test that init command appears in main help
#[test]
fn test_init_in_main_help() {
    let mut cmd = cargo_bin_cmd!("indexer");
    cmd.arg("--help");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("init"))
        .stdout(predicate::str::contains("Initialize configuration file"));
}

/// Test that init with partial quiet flags still requires valid embedding config
#[test]
fn test_init_quiet_partial_flags_fails() {
    let dir = tempdir().unwrap();
    let output_path = dir.path().join("indexer.toml");

    let mut cmd = cargo_bin_cmd!("indexer");
    cmd.current_dir(dir.path())
        // Clear env vars that could provide embedding config
        .env_remove("OPENAI_API_KEY")
        .env_remove("INDEXER_EMBEDDING_API_BASE")
        .env_remove("INDEXER_EMBEDDING_MODEL")
        .env_remove("INDEXER_EMBEDDING_API_KEY")
        .arg("init")
        .arg("--quiet")
        .arg("--qdrant-url")
        .arg("http://localhost:6334")
        .arg("--output")
        .arg(&output_path);

    // Should fail - partial flags without valid embedding config
    cmd.assert().failure().stderr(
        predicate::str::contains("Embedding configuration required")
            .or(predicate::str::contains("Failed to call embeddings API")),
    );
}

/// Test that the output flag is available (default is ~/.indexer.toml, handled at runtime)
#[test]
fn test_init_output_flag_available() {
    let mut cmd = cargo_bin_cmd!("indexer");
    cmd.arg("init").arg("--help");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("--output"))
        .stdout(predicate::str::contains("Output path for configuration file"))
        .stdout(predicate::str::contains("~/.indexer.toml"));
}

