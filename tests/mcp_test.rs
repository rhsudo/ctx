//! Integration tests for the MCP server
//!
//! These tests verify MCP tool definitions and server configuration.
//! Tests that require external services are marked with `#[ignore]`.

use serde_json::json;
use std::fs;
use tempfile::TempDir;

/// Helper to create a test directory with sample files
fn create_test_files() -> TempDir {
    let temp_dir = TempDir::new().expect("Failed to create temp dir");

    let test_file = temp_dir.path().join("example.rs");
    fs::write(
        &test_file,
        r#"
/// A sample function for testing
pub fn greet(name: &str) -> String {
    format!("Hello, {}!", name)
}

/// Calculate fibonacci number
pub fn fibonacci(n: u32) -> u32 {
    match n {
        0 => 0,
        1 => 1,
        _ => fibonacci(n - 1) + fibonacci(n - 2),
    }
}
"#,
    )
    .expect("Failed to write test file");

    temp_dir
}

#[test]
fn test_mcp_server_info() {
    let config = indexer::config::Config::default();
    let _server = indexer::mcp::McpServer::new(config, Some("test_index".to_string()), None);

    // Server should be created successfully
    assert!(true, "Server created successfully");
}

#[test]
fn test_config_for_mcp() {
    let config = indexer::config::Config::default();

    // Verify MCP config defaults
    assert_eq!(config.mcp.transport, "stdio");
    assert_eq!(config.mcp.sse_port, 8080);
}

#[test]
fn test_mcp_sse_config() {
    let toml_content = r#"
[mcp]
transport = "sse"
sse_port = 9999
"#;

    let config: indexer::config::Config =
        toml::from_str(toml_content).expect("Failed to parse TOML");

    assert_eq!(config.mcp.transport, "sse");
    assert_eq!(config.mcp.sse_port, 9999);
}

#[test]
fn test_search_result_serialization() {
    let result = indexer::search::SearchResult {
        file_path: "/path/to/file.rs".to_string(),
        start_line: 10,
        end_line: 20,
        language: Some("rust".to_string()),
        content: "fn example() {}".to_string(),
        score: 0.95,
    };

    let json = serde_json::to_value(&result).expect("Failed to serialize");

    assert_eq!(json["file_path"], "/path/to/file.rs");
    assert_eq!(json["start_line"], 10);
    assert_eq!(json["end_line"], 20);
    assert_eq!(json["language"], "rust");
    assert_eq!(json["content"], "fn example() {}");
    assert!(json["score"].as_f64().unwrap() > 0.9);
}

#[test]
fn test_search_result_format() {
    let results = vec![
        indexer::search::SearchResult {
            file_path: "src/main.rs".to_string(),
            start_line: 1,
            end_line: 10,
            language: Some("rust".to_string()),
            content: "fn main() {\n    println!(\"Hello\");\n}".to_string(),
            score: 0.95,
        },
        indexer::search::SearchResult {
            file_path: "src/lib.rs".to_string(),
            start_line: 5,
            end_line: 15,
            language: Some("rust".to_string()),
            content: "pub fn greet() {}".to_string(),
            score: 0.80,
        },
    ];

    let formatted = indexer::search::format_results(&results);

    // Check that formatting includes key information
    assert!(formatted.contains("src/main.rs"), "Should include file path");
    assert!(formatted.contains("lines 1-10"), "Should include line range");
    assert!(formatted.contains("0.95"), "Should include score");
    assert!(formatted.contains("rust"), "Should include language");
    assert!(formatted.contains("fn main()"), "Should include content");
}

#[test]
fn test_tool_parameter_validation() {
    // Test search_code parameters
    let valid_search = json!({
        "query": "authentication handler",
        "limit": 10
    });

    assert!(valid_search["query"].is_string());
    assert!(valid_search["limit"].is_number());

    // Test get_file parameters
    let valid_get_file = json!({
        "path": "/path/to/file.rs"
    });

    assert!(valid_get_file["path"].is_string());

    // Test list_files parameters
    let valid_list_files = json!({
        "pattern": "*.rs"
    });

    assert!(valid_list_files["pattern"].is_string());

    // Empty pattern should also be valid
    let empty_list_files = json!({});
    assert!(empty_list_files.is_object());
}

/// Integration test that requires Qdrant and embedding endpoint
/// Run with: `cargo test -- --ignored`
#[test]
#[ignore]
fn test_mcp_search_tool_execution() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_files();
        let config = indexer::config::Config::default();

        // Index the test files first
        let pipeline = indexer::indexer::IndexingPipeline::new(config.clone());
        pipeline
            .index(temp_dir.path(), "mcp_test", true)
            .await
            .expect("Indexing failed");

        // Test search through the search engine (same as MCP tool uses)
        let search_engine = indexer::search::SearchEngine::new(config)
            .await
            .expect("Failed to create search engine");

        let results = search_engine
            .search("mcp_test", "fibonacci function", 5)
            .await
            .expect("Search failed");

        assert!(!results.is_empty(), "Should find fibonacci-related results");

        // Verify result structure
        for result in &results {
            assert!(!result.file_path.is_empty());
            assert!(result.start_line > 0);
            assert!(result.end_line >= result.start_line);
            assert!(result.score >= 0.0 && result.score <= 1.0);
        }
    });
}

/// Integration test for get_file functionality
/// This test doesn't require external services
#[test]
fn test_get_file_functionality() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_files();
        let test_file_path = temp_dir.path().join("example.rs");

        // Read the file directly (same as get_file tool does)
        let content = tokio::fs::read_to_string(&test_file_path)
            .await
            .expect("Failed to read file");

        assert!(content.contains("pub fn greet"));
        assert!(content.contains("pub fn fibonacci"));
    });
}

/// Integration test for list_files pattern matching
#[test]
fn test_list_files_pattern_matching() {
    let temp_dir = TempDir::new().expect("Failed to create temp dir");

    // Create various files
    fs::write(temp_dir.path().join("main.rs"), "fn main() {}").unwrap();
    fs::write(temp_dir.path().join("lib.rs"), "pub fn lib() {}").unwrap();
    fs::write(temp_dir.path().join("script.py"), "def main(): pass").unwrap();
    fs::write(temp_dir.path().join("readme.md"), "# Readme").unwrap();

    // Test file discovery with patterns
    let mut config = indexer::config::IndexingConfig::default();
    config.file_patterns = vec!["*.rs".to_string()];

    let discovery = indexer::indexer::FileDiscovery::new(config);
    let files = discovery.discover(temp_dir.path()).expect("Discovery failed");

    // Should only find .rs files
    assert_eq!(files.len(), 2);
    for file in files {
        assert!(file.extension().map(|e| e == "rs").unwrap_or(false));
    }
}

/// Test MCP server can be configured for different transports
#[test]
fn test_mcp_transport_configuration() {
    // Stdio transport (default)
    let stdio_config = indexer::config::Config::default();
    assert_eq!(stdio_config.mcp.transport, "stdio");

    // SSE transport
    let sse_toml = r#"
[mcp]
transport = "sse"
sse_port = 3000
"#;
    let sse_config: indexer::config::Config = toml::from_str(sse_toml).unwrap();
    assert_eq!(sse_config.mcp.transport, "sse");
    assert_eq!(sse_config.mcp.sse_port, 3000);
}

/// Integration test for MCP server with SSE transport
/// Run with: `cargo test -- --ignored`
#[test]
#[ignore]
fn test_mcp_sse_server_startup() {
    use tokio::runtime::Runtime;
    use std::time::Duration;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let config = indexer::config::Config::default();
        let server = indexer::mcp::McpServer::new(config, Some("sse_test".to_string()), None);

        // Try to start SSE server on a random port
        // This will fail if port is in use, but tests the startup logic
        let port = 19999; // Use a high port unlikely to be in use

        // Start server in background
        let handle = tokio::spawn(async move {
            // This will block, so we'll cancel it
            let _ = server.serve_sse("127.0.0.1", port).await;
        });

        // Give it a moment to start
        tokio::time::sleep(Duration::from_millis(100)).await;

        // Cancel the server
        handle.abort();

        println!("SSE server startup test completed");
    });
}

// ============================================================================
// Tests for QueryEngine and ask_codebase tool
// ============================================================================

#[test]
fn test_query_response_serialization() {
    let response = indexer::mcp::QueryResponse {
        answer: "The codebase uses a modular architecture.".to_string(),
        reasoning: "Searched for: \"architecture\"\nSearched for: \"module structure\"".to_string(),
        references: vec![
            indexer::search::SearchResult {
                file_path: "src/lib.rs".to_string(),
                start_line: 1,
                end_line: 10,
                language: Some("rust".to_string()),
                content: "mod config;\nmod search;".to_string(),
                score: 0.95,
            }
            .into(),
        ],
    };

    let json = serde_json::to_value(&response).expect("Failed to serialize QueryResponse");

    assert!(json["answer"].is_string());
    assert!(json["reasoning"].is_string());
    assert!(json["references"].is_array());

    let refs = json["references"].as_array().unwrap();
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0]["file_path"], "src/lib.rs");
    assert_eq!(refs[0]["start_line"], 1);
    assert_eq!(refs[0]["end_line"], 10);
}

#[test]
fn test_chat_config_defaults() {
    let config = indexer::config::ChatConfig::default();

    assert_eq!(config.model, "gpt-4o-mini");
    assert!(config.api_base.is_none());
    assert!(config.api_key.is_none());
    assert_eq!(config.max_iterations, 3);
}

#[test]
fn test_chat_config_from_toml() {
    let toml_content = r#"
[chat]
model = "gpt-4"
api_base = "http://localhost:8080/v1"
api_key = "test-key"
max_iterations = 5
"#;

    let config: indexer::config::Config =
        toml::from_str(toml_content).expect("Failed to parse TOML");

    let chat = config.chat.expect("Chat config should be present");
    assert_eq!(chat.model, "gpt-4");
    assert_eq!(chat.api_base, Some("http://localhost:8080/v1".to_string()));
    assert_eq!(chat.api_key, Some("test-key".to_string()));
    assert_eq!(chat.max_iterations, 5);
}

#[test]
fn test_is_chat_configured() {
    // Not configured (no chat section)
    let config_no_chat = indexer::config::Config::default();
    assert!(!config_no_chat.is_chat_configured());

    // Configured with api_key
    let toml_with_key = r#"
[chat]
model = "gpt-4"
api_key = "test-key"
"#;
    let config_with_key: indexer::config::Config = toml::from_str(toml_with_key).unwrap();
    assert!(config_with_key.is_chat_configured());

    // Configured with api_base (local endpoint)
    let toml_with_base = r#"
[chat]
model = "llama"
api_base = "http://localhost:11434/v1"
"#;
    let config_with_base: indexer::config::Config = toml::from_str(toml_with_base).unwrap();
    assert!(config_with_base.is_chat_configured());
}

#[test]
fn test_ask_codebase_tool_parameters() {
    // Test ask_codebase parameters structure
    let valid_ask = json!({
        "question": "How does authentication work in this codebase?"
    });

    assert!(valid_ask["question"].is_string());

    // Question is required
    let invalid_ask = json!({});
    assert!(invalid_ask["question"].is_null());
}

#[test]
fn test_config_get_set_chat_keys() {
    let mut config = indexer::config::Config::default();

    // Initially chat is None
    assert!(config.get("chat.model").is_none());
    assert!(config.get("chat.api_base").is_none());
    assert!(config.get("chat.max_iterations").is_none());

    // Set values
    config.set("chat.model", "gpt-4").unwrap();
    config.set("chat.api_base", "http://localhost:8080/v1").unwrap();
    config.set("chat.max_iterations", "5").unwrap();

    // Verify values
    assert_eq!(config.get("chat.model"), Some("gpt-4".to_string()));
    assert_eq!(
        config.get("chat.api_base"),
        Some("http://localhost:8080/v1".to_string())
    );
    assert_eq!(config.get("chat.max_iterations"), Some("5".to_string()));
}

/// Integration test for ask_codebase that requires chat model and Qdrant
/// Run with: `cargo test -- --ignored`
#[test]
#[ignore]
fn test_ask_codebase_integration() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_files();

        // Create config with chat enabled
        let mut config = indexer::config::Config::default();
        config.chat = Some(indexer::config::ChatConfig::default());

        // Index the test files first
        let pipeline = indexer::indexer::IndexingPipeline::new(config.clone());
        pipeline
            .index(temp_dir.path(), "ask_test", true)
            .await
            .expect("Indexing failed");

        // Create search engine and query engine
        let search_engine = std::sync::Arc::new(
            indexer::search::SearchEngine::new(config.clone())
                .await
                .expect("Failed to create search engine"),
        );

        let query_engine = indexer::mcp::QueryEngine::new(
            config.chat.unwrap(),
            search_engine,
            "ask_test".to_string(),
        )
        .expect("Failed to create query engine");

        // Ask a question
        let response = query_engine
            .query("What functions are defined in the codebase?")
            .await
            .expect("Query failed");

        // Verify response structure
        assert!(!response.answer.is_empty(), "Answer should not be empty");
        // Reasoning may be empty if only one search was needed
        // References should have been collected
        println!("Answer: {}", response.answer);
        println!("Reasoning: {}", response.reasoning);
        println!("References: {:?}", response.references);
    });
}

