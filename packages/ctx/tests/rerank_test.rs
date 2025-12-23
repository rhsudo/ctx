//! Integration tests for reranking functionality
//!
//! These tests verify the reranking service configuration, fallback behavior,
//! and backward compatibility with configs that don't have rerank sections.

use ctx::config::{Config, RerankConfig, RerankProvider, RerankWorkflow};
use tempfile::tempdir;

// ==============================
// RerankService Unit Tests (with mocked responses)
// ==============================

#[test]
fn test_rerank_service_disabled_by_default() {
    let config = Config::default();
    // Reranking should be disabled when no explicit configuration
    assert!(!config.embedding.rerank.enabled);
    assert!(!config.is_rerank_server_configured());
}

#[test]
fn test_rerank_service_enabled_with_api_base() {
    let mut config = Config::default();
    config.embedding.rerank.enabled = true;
    config.embedding.rerank.api_base = Some("http://localhost:39000".to_string());

    assert!(config.is_rerank_server_configured());
}

#[test]
fn test_rerank_service_disabled_provider_overrides_enabled() {
    let mut config = Config::default();
    config.embedding.rerank.enabled = true;
    config.embedding.rerank.api_base = Some("http://localhost:39000".to_string());
    config.embedding.rerank.provider = RerankProvider::Disabled;

    // Even with enabled=true and api_base set, Disabled provider should disable it
    assert!(!config.is_rerank_server_configured());
}

// ==============================
// Backward Compatibility Tests
// ==============================

#[test]
fn test_backward_compatibility_minimal_config() {
    // Test minimal config that was valid before reranking was added
    let toml_str = r#"
[embedding]
model = "text-embedding-3-small"

[qdrant]
url = "http://localhost:6334"
"#;

    let config: Config = toml::from_str(toml_str).expect("Should parse minimal config");

    // All defaults should apply
    assert!(!config.embedding.rerank.enabled);
    assert_eq!(config.embedding.batch_size, 100);
    assert!(config.query.rerank.codebase_search);
    assert!(config.query.rerank.docs_search);
    assert!(config.query.rerank.web_research);
}

#[test]
fn test_backward_compatibility_full_old_config() {
    // Test a full config from before reranking was added
    let toml_str = r#"
[embedding]
provider = "openai"
model = "text-embedding-3-small"
api_base = "http://localhost:11434/v1"
api_key = "test-key"
vector_size = 1536

[qdrant]
url = "http://localhost:6334"
collection_prefix = "my-project"

[indexing]
chunk_size = 2000
chunk_overlap = 200

[mcp]
transport = "stdio"
"#;

    let config: Config = toml::from_str(toml_str).expect("Should parse old config format");

    // Embedding config preserved
    assert_eq!(config.embedding.model, "text-embedding-3-small");
    assert_eq!(
        config.embedding.api_base,
        Some("http://localhost:11434/v1".to_string())
    );
    assert_eq!(config.embedding.vector_size, 1536);

    // Rerank defaults
    assert!(!config.embedding.rerank.enabled);
    assert_eq!(config.embedding.rerank.provider, RerankProvider::Auto);
    assert_eq!(config.embedding.batch_size, 100);
}

#[test]
fn test_backward_compatibility_config_save_load_roundtrip() {
    let dir = tempdir().expect("Failed to create temp dir");
    let config_path = dir.path().join("ctx.toml");

    // Create config without rerank section
    let mut config = Config::default();
    config.embedding.model = "test-model".to_string();
    config.embedding.api_base = Some("http://test:1234".to_string());

    // Save and reload
    config.save_to(config_path.clone()).expect("Failed to save");
    let loaded = Config::load(Some(&config_path)).expect("Failed to load");

    // Original values preserved
    assert_eq!(loaded.embedding.model, "test-model");
    assert_eq!(
        loaded.embedding.api_base,
        Some("http://test:1234".to_string())
    );

    // Rerank defaults still apply
    assert!(!loaded.embedding.rerank.enabled);
    assert_eq!(loaded.embedding.batch_size, 100);
}

// ==============================
// Configuration Validation Tests
// ==============================

#[test]
fn test_rerank_config_validation_url_formats() {
    let valid_urls = [
        "http://localhost:39000",
        "https://api.example.com",
        "http://192.168.1.1:8080",
        "http://rerank-service.local:9000/v1",
    ];

    for url in valid_urls {
        let mut config = Config::default();
        config.embedding.rerank.enabled = true;
        config.embedding.rerank.api_base = Some(url.to_string());

        assert!(
            config.is_rerank_server_configured(),
            "URL {} should be valid",
            url
        );
    }
}

#[test]
fn test_rerank_config_validation_invalid_urls() {
    let invalid_urls = ["not-a-url", "ftp://example.com", "", "localhost:8080"];

    for url in invalid_urls {
        let mut config = Config::default();
        config.embedding.rerank.enabled = true;
        config.embedding.rerank.api_base = Some(url.to_string());

        assert!(
            !config.is_rerank_server_configured(),
            "URL {} should be invalid",
            url
        );
    }
}

#[test]
fn test_rerank_workflow_configuration() {
    let toml_str = r#"
[embedding]
model = "test-model"

[embedding.rerank]
enabled = true
api_base = "http://localhost:39000"

[query.rerank]
codebase_search = true
docs_search = false
web_research = true
"#;

    let config: Config = toml::from_str(toml_str).expect("Should parse");

    assert!(config.is_rerank_enabled_for_workflow(RerankWorkflow::CodebaseSearch));
    assert!(!config.is_rerank_enabled_for_workflow(RerankWorkflow::DocsSearch));
    assert!(config.is_rerank_enabled_for_workflow(RerankWorkflow::WebResearch));
}

#[test]
fn test_rerank_workflow_disabled_when_server_not_configured() {
    let mut config = Config::default();
    // Workflow flags are true by default but server not configured
    config.query.rerank.codebase_search = true;
    config.query.rerank.docs_search = true;

    // Even with workflow flags true, if server not configured, should return false
    assert!(!config.is_rerank_enabled_for_workflow(RerankWorkflow::CodebaseSearch));
    assert!(!config.is_rerank_enabled_for_workflow(RerankWorkflow::DocsSearch));
}

// ==============================
// Batch Size Configuration Tests
// ==============================

#[test]
fn test_batch_size_default() {
    let config = Config::default();
    assert_eq!(config.embedding.batch_size, 100);
}

#[test]
fn test_batch_size_custom() {
    let toml_str = r#"
[embedding]
model = "test-model"
batch_size = 50
"#;

    let config: Config = toml::from_str(toml_str).expect("Should parse");
    assert_eq!(config.embedding.batch_size, 50);
}

#[test]
fn test_batch_size_preserved_in_roundtrip() {
    let dir = tempdir().expect("Failed to create temp dir");
    let config_path = dir.path().join("ctx.toml");

    let mut config = Config::default();
    config.embedding.batch_size = 75;

    config.save_to(config_path.clone()).expect("Failed to save");
    let loaded = Config::load(Some(&config_path)).expect("Failed to load");

    assert_eq!(loaded.embedding.batch_size, 75);
}

// ==============================
// Provider Type Tests
// ==============================

#[test]
fn test_provider_types_from_toml() {
    let test_cases = [
        ("openai-compatible", RerankProvider::OpenAICompatible),
        ("native", RerankProvider::Native),
        ("auto", RerankProvider::Auto),
        ("disabled", RerankProvider::Disabled),
    ];

    for (provider_str, expected) in test_cases {
        let toml_str = format!(
            r#"
[embedding]
model = "test-model"

[embedding.rerank]
enabled = true
provider = "{}"
"#,
            provider_str
        );

        let config: Config = toml::from_str(&toml_str)
            .unwrap_or_else(|_| panic!("Should parse provider: {}", provider_str));
        assert_eq!(
            config.embedding.rerank.provider, expected,
            "Provider {} should match",
            provider_str
        );
    }
}

// ==============================
// RerankService Async Tests (require tokio runtime)
// ==============================

#[tokio::test]
async fn test_rerank_service_creation_from_config() {
    use ctx_search::RerankService;

    let config = RerankConfig::default();

    // Should create successfully even with default (disabled) config
    let service = RerankService::from_config(config.clone(), None);
    assert!(service.is_ok());

    let service = service.unwrap();
    assert!(!service.is_enabled());
}

#[tokio::test]
async fn test_rerank_service_returns_empty_when_disabled() {
    use ctx_search::{RerankRequest, RerankService};

    let config = RerankConfig::default();
    let service = RerankService::from_config(config, None).unwrap();

    let request = RerankRequest {
        query: "test query".to_string(),
        documents: vec!["doc1".to_string(), "doc2".to_string()],
        top_k: 2,
    };

    let results = service.rerank(request).await;
    assert!(results.is_ok());
    assert!(results.unwrap().is_empty());
}

#[tokio::test]
async fn test_rerank_service_enabled_but_no_endpoint_fails_gracefully() {
    use ctx_search::{RerankRequest, RerankService};

    let mut config = RerankConfig::default();
    config.enabled = true;
    // No api_base set - should fail gracefully

    let service = RerankService::from_config(config, None).unwrap();

    let request = RerankRequest {
        query: "test query".to_string(),
        documents: vec!["doc1".to_string(), "doc2".to_string()],
        top_k: 2,
    };

    // Should handle missing endpoint gracefully (return error or empty)
    let results = service.rerank(request).await;
    // The service logs a warning but continues - it will error when trying to rerank
    assert!(results.is_err());
}

// ==============================
// Integration Test with External Service (requires running rerank server)
// ==============================

/// Full integration test that requires a running rerank server
/// Run with: `cargo test test_rerank_with_real_server -- --ignored`
#[tokio::test]
#[ignore]
async fn test_rerank_with_real_server() {
    use ctx_search::{RerankRequest, RerankService};

    let mut config = RerankConfig::default();
    config.enabled = true;
    config.provider = RerankProvider::Auto;
    config.api_base = Some("http://localhost:39000".to_string());
    config.top_k = 5;

    let service = RerankService::from_config(config, None).expect("Failed to create service");

    let request = RerankRequest {
        query: "capital of France".to_string(),
        documents: vec![
            "Paris is the capital and largest city of France.".to_string(),
            "Berlin is the capital of Germany.".to_string(),
            "London is the capital of the United Kingdom.".to_string(),
            "France is a country in Western Europe.".to_string(),
        ],
        top_k: 4,
    };

    let results = service.rerank(request).await.expect("Reranking failed");

    // The Paris document should rank highest
    assert!(!results.is_empty());
    assert_eq!(results[0].index, 0, "Paris document should rank first");
    assert!(results[0].score > results[1].score, "First result should have highest score");

    println!("Rerank results:");
    for result in &results {
        println!("  Index: {}, Score: {:.4}", result.index, result.score);
    }
}
