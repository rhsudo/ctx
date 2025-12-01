use indexer::config::Config;
use tempfile::tempdir;

#[test]
fn test_config_get_embedding_model() {
    let config = Config::default();
    assert_eq!(
        config.get("embedding.model"),
        Some("text-embedding-3-small".to_string())
    );
}

#[test]
fn test_config_get_embedding_vector_size() {
    let config = Config::default();
    assert_eq!(config.get("embedding.vector_size"), Some("1536".to_string()));
}

#[test]
fn test_config_get_qdrant_url() {
    let config = Config::default();
    assert_eq!(
        config.get("qdrant.url"),
        Some("http://localhost:6334".to_string())
    );
}

#[test]
fn test_config_get_unknown_key() {
    let config = Config::default();
    assert_eq!(config.get("unknown.key"), None);
}

#[test]
fn test_config_set_embedding_model() {
    let mut config = Config::default();
    config.set("embedding.model", "nomic-embed-text").unwrap();
    assert_eq!(
        config.get("embedding.model"),
        Some("nomic-embed-text".to_string())
    );
}

#[test]
fn test_config_set_embedding_api_base() {
    let mut config = Config::default();
    config
        .set("embedding.api_base", "http://localhost:11434/v1")
        .unwrap();
    assert_eq!(
        config.get("embedding.api_base"),
        Some("http://localhost:11434/v1".to_string())
    );
}

#[test]
fn test_config_set_vector_size() {
    let mut config = Config::default();
    config.set("embedding.vector_size", "768").unwrap();
    assert_eq!(config.get("embedding.vector_size"), Some("768".to_string()));
}

#[test]
fn test_config_set_invalid_vector_size() {
    let mut config = Config::default();
    let result = config.set("embedding.vector_size", "not_a_number");
    assert!(result.is_err());
}

#[test]
fn test_config_set_unknown_key() {
    let mut config = Config::default();
    let result = config.set("unknown.key", "value");
    assert!(result.is_err());
}

#[test]
fn test_config_display() {
    let config = Config::default();
    let display = config.display().unwrap();
    assert!(display.contains("[embedding]"));
    assert!(display.contains("[qdrant]"));
    assert!(display.contains("[indexing]"));
    assert!(display.contains("[mcp]"));
}

#[test]
fn test_is_embeddings_configured_with_api_base() {
    let mut config = Config::default();
    config.embedding.api_base = Some("http://localhost:11434/v1".to_string());
    assert!(config.is_embeddings_configured());
}

#[test]
fn test_is_embeddings_configured_with_api_key() {
    let mut config = Config::default();
    config.embedding.api_key = Some("sk-test-key".to_string());
    assert!(config.is_embeddings_configured());
}

#[test]
fn test_is_embeddings_not_configured_default() {
    let config = Config::default();
    // Without OPENAI_API_KEY env var, should be unconfigured
    if std::env::var("OPENAI_API_KEY").is_err() {
        assert!(!config.is_embeddings_configured());
    }
}

#[test]
fn test_config_save_and_load() {
    let dir = tempdir().unwrap();
    let original_dir = std::env::current_dir().unwrap();

    // Change to temp directory
    std::env::set_current_dir(&dir).unwrap();

    // Create and save config
    let mut config = Config::default();
    config.embedding.model = "test-model".to_string();
    config.embedding.api_base = Some("http://test:1234".to_string());
    config.save().unwrap();

    // Verify file was created
    let config_path = dir.path().join("indexer.toml");
    assert!(config_path.exists());

    // Load the config
    let loaded = Config::load(Some(&config_path)).unwrap();
    assert_eq!(loaded.embedding.model, "test-model");
    assert_eq!(
        loaded.embedding.api_base,
        Some("http://test:1234".to_string())
    );

    // Restore original directory
    std::env::set_current_dir(original_dir).unwrap();
}

#[test]
fn test_config_all_keys() {
    let mut config = Config::default();

    // Test all supported keys
    let keys = [
        ("embedding.model", "test-model"),
        ("embedding.api_base", "http://test"),
        ("embedding.api_key", "test-key"),
        ("embedding.vector_size", "512"),
        ("qdrant.url", "http://qdrant:6334"),
        ("qdrant.collection_prefix", "test"),
        ("indexing.chunk_size", "2000"),
        ("indexing.chunk_overlap", "400"),
        ("mcp.transport", "sse"),
        ("mcp.sse_port", "9090"),
    ];

    for (key, value) in keys {
        config.set(key, value).unwrap();
        assert!(
            config.get(key).is_some(),
            "Key {} should be retrievable",
            key
        );
    }
}

