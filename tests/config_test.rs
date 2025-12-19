use ctx::config::{
    Config, EmbeddingConfig, InitOptions, RerankConfig, RerankProvider, RerankWorkflow,
    RerankWorkflowConfig,
};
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
    assert_eq!(
        config.get("embedding.vector_size"),
        Some("4096".to_string())
    );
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
    let config_path = dir.path().join("ctx.toml");

    // Create and save config to specific path
    let mut config = Config::default();
    config.embedding.model = "test-model".to_string();
    config.embedding.api_base = Some("http://test:1234".to_string());
    config.save_to(config_path.clone()).unwrap();

    // Verify file was created
    assert!(config_path.exists());

    // Load the config
    let loaded = Config::load(Some(&config_path)).unwrap();
    assert_eq!(loaded.embedding.model, "test-model");
    assert_eq!(
        loaded.embedding.api_base,
        Some("http://test:1234".to_string())
    );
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

#[test]
fn test_init_options_apply_all_flags() {
    let mut config = Config::default();
    let options = InitOptions {
        embedding_api_base: Some("http://test-embed:11434/v1".to_string()),
        embedding_model: Some("test-embed-model".to_string()),
        embedding_api_key: Some("embed-key".to_string()),
        qdrant_url: Some("http://test-qdrant:6334".to_string()),
        qdrant_collection_prefix: Some("test-prefix".to_string()),
        chat_api_base: Some("http://test-chat:11434/v1".to_string()),
        chat_model: Some("test-chat-model".to_string()),
        chat_api_key: Some("chat-key".to_string()),
    };

    let embeddings_configured = config.apply_init_options(&options);

    assert!(embeddings_configured);
    assert_eq!(
        config.embedding.api_base,
        Some("http://test-embed:11434/v1".to_string())
    );
    assert_eq!(config.embedding.model, "test-embed-model");
    assert_eq!(config.embedding.api_key, Some("embed-key".to_string()));
    assert_eq!(config.qdrant.url, "http://test-qdrant:6334");
    assert_eq!(config.qdrant.collection_prefix, "test-prefix");
    assert!(config.chat.is_some());
    let chat = config.chat.unwrap();
    assert_eq!(chat.api_base, Some("http://test-chat:11434/v1".to_string()));
    assert_eq!(chat.model, "test-chat-model");
    assert_eq!(chat.api_key, Some("chat-key".to_string()));
}

#[test]
fn test_init_options_partial_flags() {
    let mut config = Config::default();
    let options = InitOptions {
        embedding_api_base: Some("http://partial-embed:11434/v1".to_string()),
        embedding_model: None, // Should keep default
        embedding_api_key: None,
        qdrant_url: None, // Should keep default
        qdrant_collection_prefix: Some("partial-prefix".to_string()),
        chat_api_base: None,
        chat_model: None,
        chat_api_key: None,
    };

    let embeddings_configured = config.apply_init_options(&options);

    assert!(embeddings_configured);
    assert_eq!(
        config.embedding.api_base,
        Some("http://partial-embed:11434/v1".to_string())
    );
    // Model should remain default
    assert_eq!(config.embedding.model, "text-embedding-3-small");
    // Qdrant URL should remain default
    assert_eq!(config.qdrant.url, "http://localhost:6334");
    // Collection prefix should be updated
    assert_eq!(config.qdrant.collection_prefix, "partial-prefix");
    // Chat should not be created when no chat options provided
    assert!(config.chat.is_none());
}

#[test]
fn test_init_options_empty() {
    let mut config = Config::default();
    let options = InitOptions::default();

    let embeddings_configured = config.apply_init_options(&options);

    // Without CLI args or env vars, embeddings not configured from options
    assert!(!embeddings_configured);
    // All values should remain at defaults
    assert_eq!(config.embedding.api_base, None);
    assert_eq!(config.embedding.model, "text-embedding-3-small");
    assert_eq!(config.qdrant.url, "http://localhost:6334");
}

#[test]
fn test_config_save_to_custom_path() {
    let dir = tempdir().unwrap();
    let custom_path = dir.path().join("custom-config.toml");

    let mut config = Config::default();
    config.embedding.model = "custom-model".to_string();
    config.embedding.api_base = Some("http://custom:1234".to_string());

    config.save_to(custom_path.clone()).unwrap();

    // Verify file was created at custom path
    assert!(custom_path.exists());

    // Load and verify
    let loaded = Config::load(Some(&custom_path)).unwrap();
    assert_eq!(loaded.embedding.model, "custom-model");
    assert_eq!(
        loaded.embedding.api_base,
        Some("http://custom:1234".to_string())
    );
}

// ==============================
// embed-rerank and Reranking Config Tests
// ==============================

#[test]
fn test_embedding_batch_size_default() {
    let config = EmbeddingConfig::default();
    // Default batch size should be 100 for embed-rerank compatibility
    assert_eq!(config.batch_size, 100);
}

#[test]
fn test_rerank_config_default() {
    let config = RerankConfig::default();
    // Reranking disabled by default
    assert!(!config.enabled);
    assert_eq!(config.provider, RerankProvider::Auto);
    assert!(config.api_base.is_none());
    assert_eq!(config.model, "default");
    assert_eq!(config.top_k, 20);
    assert_eq!(config.score_threshold, 0.0);
    assert_eq!(config.timeout_secs, 30);
}

#[test]
fn test_rerank_provider_serialization() {
    // Test OpenAI-compatible
    let openai = RerankProvider::OpenAICompatible;
    let json = serde_json::to_string(&openai).unwrap();
    assert_eq!(json, "\"openai-compatible\"");

    // Test Native
    let native = RerankProvider::Native;
    let json = serde_json::to_string(&native).unwrap();
    assert_eq!(json, "\"native\"");

    // Test Auto
    let auto = RerankProvider::Auto;
    let json = serde_json::to_string(&auto).unwrap();
    assert_eq!(json, "\"auto\"");

    // Test Disabled
    let disabled = RerankProvider::Disabled;
    let json = serde_json::to_string(&disabled).unwrap();
    assert_eq!(json, "\"disabled\"");
}

#[test]
fn test_rerank_provider_deserialization() {
    let openai: RerankProvider = serde_json::from_str("\"openai-compatible\"").unwrap();
    assert_eq!(openai, RerankProvider::OpenAICompatible);

    let native: RerankProvider = serde_json::from_str("\"native\"").unwrap();
    assert_eq!(native, RerankProvider::Native);

    let auto: RerankProvider = serde_json::from_str("\"auto\"").unwrap();
    assert_eq!(auto, RerankProvider::Auto);

    let disabled: RerankProvider = serde_json::from_str("\"disabled\"").unwrap();
    assert_eq!(disabled, RerankProvider::Disabled);
}

#[test]
fn test_rerank_workflow_config_default() {
    let config = RerankWorkflowConfig::default();
    // All workflow reranking enabled by default
    assert!(config.codebase_search);
    assert!(config.docs_search);
    assert!(config.web_research);
}

#[test]
fn test_config_with_rerank_enabled() {
    let toml_str = r#"
[embedding]
model = "test-model"
batch_size = 50

[embedding.rerank]
enabled = true
provider = "openai-compatible"
api_base = "http://localhost:39000"
model = "reranker-model"
top_k = 10
score_threshold = 0.5
timeout_secs = 60

[query.rerank]
codebase_search = true
docs_search = false
web_research = true
"#;

    let config: Config = toml::from_str(toml_str).unwrap();

    // Verify embedding config
    assert_eq!(config.embedding.batch_size, 50);

    // Verify rerank config
    assert!(config.embedding.rerank.enabled);
    assert_eq!(
        config.embedding.rerank.provider,
        RerankProvider::OpenAICompatible
    );
    assert_eq!(
        config.embedding.rerank.api_base,
        Some("http://localhost:39000".to_string())
    );
    assert_eq!(config.embedding.rerank.model, "reranker-model");
    assert_eq!(config.embedding.rerank.top_k, 10);
    assert_eq!(config.embedding.rerank.score_threshold, 0.5);
    assert_eq!(config.embedding.rerank.timeout_secs, 60);

    // Verify workflow config
    assert!(config.query.rerank.codebase_search);
    assert!(!config.query.rerank.docs_search);
    assert!(config.query.rerank.web_research);
}

#[test]
fn test_config_backward_compatibility_no_rerank_section() {
    // Test that old configs without rerank section still work
    let toml_str = r#"
[embedding]
model = "text-embedding-3-small"
api_base = "http://localhost:11434/v1"

[qdrant]
url = "http://localhost:6334"
"#;

    let config: Config = toml::from_str(toml_str).unwrap();

    // Rerank should be disabled by default
    assert!(!config.embedding.rerank.enabled);
    assert_eq!(config.embedding.rerank.provider, RerankProvider::Auto);

    // Batch size should use default
    assert_eq!(config.embedding.batch_size, 100);

    // Workflow rerank defaults should be true
    assert!(config.query.rerank.codebase_search);
    assert!(config.query.rerank.docs_search);
    assert!(config.query.rerank.web_research);
}

#[test]
fn test_config_partial_rerank_section() {
    // Test partial rerank config - only some fields specified
    let toml_str = r#"
[embedding]
model = "test-model"

[embedding.rerank]
enabled = true
api_base = "http://localhost:39000"
"#;

    let config: Config = toml::from_str(toml_str).unwrap();

    // Specified fields
    assert!(config.embedding.rerank.enabled);
    assert_eq!(
        config.embedding.rerank.api_base,
        Some("http://localhost:39000".to_string())
    );

    // Defaults for unspecified fields
    assert_eq!(config.embedding.rerank.provider, RerankProvider::Auto);
    assert_eq!(config.embedding.rerank.model, "default");
    assert_eq!(config.embedding.rerank.top_k, 20);
    assert_eq!(config.embedding.rerank.score_threshold, 0.0);
    assert_eq!(config.embedding.rerank.timeout_secs, 30);
}

#[test]
fn test_config_rerank_display() {
    let mut config = Config::default();
    config.embedding.rerank.enabled = true;
    config.embedding.rerank.api_base = Some("http://test:1234".to_string());

    let display = config.display().unwrap();

    // Should include rerank section
    assert!(display.contains("[embedding.rerank]"));
    assert!(display.contains("enabled = true"));
    assert!(display.contains("api_base = \"http://test:1234\""));
}

#[test]
fn test_config_save_and_load_with_rerank() {
    let dir = tempdir().unwrap();
    let config_path = dir.path().join("rerank-config.toml");

    // Create config with rerank settings
    let mut config = Config::default();
    config.embedding.batch_size = 75;
    config.embedding.rerank.enabled = true;
    config.embedding.rerank.provider = RerankProvider::Native;
    config.embedding.rerank.api_base = Some("http://embed-rerank:39000".to_string());
    config.embedding.rerank.top_k = 15;
    config.query.rerank.docs_search = false;

    config.save_to(config_path.clone()).unwrap();

    // Load and verify
    let loaded = Config::load(Some(&config_path)).unwrap();
    assert_eq!(loaded.embedding.batch_size, 75);
    assert!(loaded.embedding.rerank.enabled);
    assert_eq!(loaded.embedding.rerank.provider, RerankProvider::Native);
    assert_eq!(
        loaded.embedding.rerank.api_base,
        Some("http://embed-rerank:39000".to_string())
    );
    assert_eq!(loaded.embedding.rerank.top_k, 15);
    assert!(!loaded.query.rerank.docs_search);
}

// ==============================
// is_rerank_server_configured() Tests
// ==============================

#[test]
fn test_is_rerank_server_configured_default() {
    let config = Config::default();
    // Default config has reranking disabled
    assert!(!config.is_rerank_server_configured());
}

#[test]
fn test_is_rerank_server_configured_enabled_no_api_base() {
    let mut config = Config::default();
    config.embedding.rerank.enabled = true;
    // No API base configured - should still return false
    assert!(!config.is_rerank_server_configured());
}

#[test]
fn test_is_rerank_server_configured_enabled_with_rerank_api_base() {
    let mut config = Config::default();
    config.embedding.rerank.enabled = true;
    config.embedding.rerank.api_base = Some("http://localhost:39000".to_string());
    assert!(config.is_rerank_server_configured());
}

#[test]
fn test_is_rerank_server_configured_enabled_with_embedding_api_base() {
    let mut config = Config::default();
    config.embedding.rerank.enabled = true;
    config.embedding.api_base = Some("http://localhost:39000/v1".to_string());
    // Uses embedding API base as fallback
    assert!(config.is_rerank_server_configured());
}

#[test]
fn test_is_rerank_server_configured_disabled_provider() {
    let mut config = Config::default();
    config.embedding.rerank.enabled = true;
    config.embedding.rerank.api_base = Some("http://localhost:39000".to_string());
    config.embedding.rerank.provider = RerankProvider::Disabled;
    // Provider explicitly disabled
    assert!(!config.is_rerank_server_configured());
}

#[test]
fn test_is_rerank_server_configured_invalid_url() {
    let mut config = Config::default();
    config.embedding.rerank.enabled = true;
    config.embedding.rerank.api_base = Some("not-a-valid-url".to_string());
    // Invalid URL format
    assert!(!config.is_rerank_server_configured());
}

#[test]
fn test_is_rerank_server_configured_https_url() {
    let mut config = Config::default();
    config.embedding.rerank.enabled = true;
    config.embedding.rerank.api_base = Some("https://api.example.com/rerank".to_string());
    assert!(config.is_rerank_server_configured());
}

// ==============================
// is_rerank_enabled_for_workflow() Tests
// ==============================

#[test]
fn test_is_rerank_enabled_for_workflow_not_configured() {
    let config = Config::default();
    // When server not configured, all workflows return false
    assert!(!config.is_rerank_enabled_for_workflow(RerankWorkflow::CodebaseSearch));
    assert!(!config.is_rerank_enabled_for_workflow(RerankWorkflow::DocsSearch));
    assert!(!config.is_rerank_enabled_for_workflow(RerankWorkflow::WebResearch));
}

#[test]
fn test_is_rerank_enabled_for_workflow_configured() {
    let mut config = Config::default();
    config.embedding.rerank.enabled = true;
    config.embedding.rerank.api_base = Some("http://localhost:39000".to_string());

    // All workflows enabled by default when configured
    assert!(config.is_rerank_enabled_for_workflow(RerankWorkflow::CodebaseSearch));
    assert!(config.is_rerank_enabled_for_workflow(RerankWorkflow::DocsSearch));
    assert!(config.is_rerank_enabled_for_workflow(RerankWorkflow::WebResearch));
}

#[test]
fn test_is_rerank_enabled_for_workflow_selective() {
    let mut config = Config::default();
    config.embedding.rerank.enabled = true;
    config.embedding.rerank.api_base = Some("http://localhost:39000".to_string());
    config.query.rerank.codebase_search = true;
    config.query.rerank.docs_search = false;
    config.query.rerank.web_research = true;

    assert!(config.is_rerank_enabled_for_workflow(RerankWorkflow::CodebaseSearch));
    assert!(!config.is_rerank_enabled_for_workflow(RerankWorkflow::DocsSearch));
    assert!(config.is_rerank_enabled_for_workflow(RerankWorkflow::WebResearch));
}
