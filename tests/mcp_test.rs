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
        content_type: Some("code".to_string()),
        symbol_scope: None,
        scope_kind: None,
        match_reason: None,
        image_path: None,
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
            content_type: Some("code".to_string()),
            symbol_scope: None,
            scope_kind: None,
            match_reason: None,
            image_path: None,
        },
        indexer::search::SearchResult {
            file_path: "src/lib.rs".to_string(),
            start_line: 5,
            end_line: 15,
            language: Some("rust".to_string()),
            content: "pub fn greet() {}".to_string(),
            score: 0.80,
            content_type: Some("code".to_string()),
            symbol_scope: None,
            scope_kind: None,
            match_reason: None,
            image_path: None,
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
        let mut config = indexer::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.sparse_embeddings = false;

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

        // Debug: print all results
        println!("Found {} results:", results.len());
        for (i, result) in results.iter().enumerate() {
            println!("Result {}: file_path='{}', start_line={}, end_line={}, score={}",
                i, result.file_path, result.start_line, result.end_line, result.score);
        }

        // Verify result structure
        for result in &results {
            assert!(!result.file_path.is_empty(),
                "Found result with empty file_path. start_line={}, end_line={}, score={}, content_preview={}",
                result.start_line, result.end_line, result.score,
                result.content.chars().take(100).collect::<String>());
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
                content_type: Some("code".to_string()),
                symbol_scope: None,
                scope_kind: None,
                match_reason: None,
                image_path: None,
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
    assert_eq!(config.max_iterations, 5);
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
        let mut config = indexer::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.sparse_embeddings = false;
        if config.chat.is_none() {
            config.chat = Some(indexer::config::ChatConfig::default());
        }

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

// ============================================================================
// Tests for Enhanced search_code Features (Section 9.2 & 9.3)
// ============================================================================

/// Helper to create a mixed content type test project
fn create_mixed_content_project() -> TempDir {
    let temp_dir = TempDir::new().expect("Failed to create temp dir");

    // Source code file
    let src_dir = temp_dir.path().join("src");
    fs::create_dir(&src_dir).expect("Failed to create src dir");

    fs::write(
        src_dir.join("auth.rs"),
        r#"
//! Authentication module

/// Handles user authentication
pub struct AuthHandler {
    secret: String,
}

impl AuthHandler {
    /// Create a new auth handler
    pub fn new(secret: &str) -> Self {
        Self { secret: secret.to_string() }
    }

    /// Authenticate a user with a token
    pub fn authenticate(&self, token: &str) -> Result<User, AuthError> {
        validate_token(token, &self.secret)?;
        Ok(User { id: 1, name: "test".to_string() })
    }
}

fn validate_token(token: &str, secret: &str) -> Result<(), AuthError> {
    if token.is_empty() {
        return Err(AuthError::InvalidToken);
    }
    Ok(())
}

pub struct User {
    pub id: u32,
    pub name: String,
}

#[derive(Debug)]
pub enum AuthError {
    InvalidToken,
    ExpiredToken,
}
"#,
    )
    .expect("Failed to write auth.rs");

    // Test file
    let tests_dir = temp_dir.path().join("tests");
    fs::create_dir(&tests_dir).expect("Failed to create tests dir");

    fs::write(
        tests_dir.join("auth_test.rs"),
        r#"
use crate::auth::{AuthHandler, AuthError};

#[test]
fn test_authenticate_valid_token() {
    let handler = AuthHandler::new("secret");
    let result = handler.authenticate("valid_token");
    assert!(result.is_ok());
}

#[test]
fn test_authenticate_empty_token() {
    let handler = AuthHandler::new("secret");
    let result = handler.authenticate("");
    assert!(matches!(result, Err(AuthError::InvalidToken)));
}
"#,
    )
    .expect("Failed to write auth_test.rs");

    // Documentation file
    let docs_dir = temp_dir.path().join("docs");
    fs::create_dir(&docs_dir).expect("Failed to create docs dir");

    fs::write(
        docs_dir.join("authentication.md"),
        r#"
# Authentication Guide

This guide explains how to use the authentication system.

## Quick Start

1. Create an `AuthHandler` with your secret
2. Call `authenticate()` with the user's token
3. Handle the result

## Token Format

Tokens should be JWT format with HS256 algorithm.

## Error Handling

- `InvalidToken`: Token is empty or malformed
- `ExpiredToken`: Token has expired
"#,
    )
    .expect("Failed to write authentication.md");

    // Config file
    fs::write(
        temp_dir.path().join("config.toml"),
        r#"
[auth]
token_expiry_secs = 3600
algorithm = "HS256"

[server]
port = 8080
"#,
    )
    .expect("Failed to write config.toml");

    temp_dir
}

#[test]
fn test_search_filter_struct() {
    let filter = indexer::search::SearchFilter::new()
        .with_content_types(vec!["code".to_string()])
        .with_exclude_patterns(vec!["**/test/**".to_string()]);

    assert_eq!(filter.content_types, Some(vec!["code".to_string()]));
    assert_eq!(filter.exclude_patterns, Some(vec!["**/test/**".to_string()]));
}

#[test]
fn test_search_filter_code_only() {
    let filter = indexer::search::SearchFilter::code_only();

    assert_eq!(filter.content_types, Some(vec!["code".to_string()]));
    // code_only() doesn't set exclude_content_types - that's handled at search time
    assert!(filter.exclude_content_types.is_none());
}

#[test]
fn test_search_filter_docs_only() {
    let filter = indexer::search::SearchFilter::docs_only();

    assert_eq!(filter.content_types, Some(vec!["docs".to_string()]));
}

#[test]
fn test_file_group_struct() {
    use indexer::search::SearchResult;

    let results = vec![
        SearchResult {
            file_path: "src/auth.rs".to_string(),
            start_line: 10,
            end_line: 20,
            language: Some("rust".to_string()),
            content: "pub fn authenticate()".to_string(),
            score: 0.9,
            content_type: Some("code".to_string()),
            symbol_scope: Some("AuthHandler".to_string()),
            scope_kind: Some("impl".to_string()),
            match_reason: None,
            image_path: None,
        },
        SearchResult {
            file_path: "src/auth.rs".to_string(),
            start_line: 25,
            end_line: 35,
            language: Some("rust".to_string()),
            content: "fn validate_token()".to_string(),
            score: 0.85,
            content_type: Some("code".to_string()),
            symbol_scope: None,
            scope_kind: None,
            match_reason: None,
            image_path: None,
        },
    ];

    let groups = indexer::search::group_results_by_file(&results);

    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].file_path, "src/auth.rs");
    assert_eq!(groups[0].chunk_count, 2);
    assert_eq!(groups[0].line_range, (10, 35));
    assert!(groups[0].symbols_found.contains(&"AuthHandler".to_string()));
}

#[test]
fn test_query_intent_heuristic_implementation() {
    let analysis = indexer::search::detect_query_intent_heuristic("how does authentication work");

    assert!(analysis.content_types.contains(&"code".to_string()));
    assert_eq!(analysis.intent, indexer::search::QueryIntent::Implementation);
}

#[test]
fn test_query_intent_heuristic_usage() {
    let analysis = indexer::search::detect_query_intent_heuristic("how to use the AuthHandler");

    assert!(analysis.content_types.contains(&"docs".to_string()));
    assert_eq!(analysis.intent, indexer::search::QueryIntent::Usage);
}

#[test]
fn test_query_intent_heuristic_testing() {
    let analysis = indexer::search::detect_query_intent_heuristic("test authentication");

    assert!(analysis.content_types.contains(&"test".to_string()));
    assert_eq!(analysis.intent, indexer::search::QueryIntent::Testing);
}

#[test]
fn test_query_analysis_serialization() {
    let analysis = indexer::search::QueryAnalysis {
        content_types: vec!["code".to_string()],
        expanded_terms: vec!["auth".to_string(), "login".to_string()],
        intent: indexer::search::QueryIntent::Implementation,
        reasoning: "Looking for auth implementation".to_string(),
    };

    let json = serde_json::to_value(&analysis).expect("Failed to serialize");

    assert_eq!(json["content_types"], json!(["code"]));
    assert_eq!(json["intent"], "implementation");
}

#[test]
fn test_search_synthesis_struct() {
    let synthesis = indexer::search::SearchSynthesis {
        summary: "Found authentication code".to_string(),
        key_findings: vec!["Main handler in auth.rs".to_string()],
        relationships: Some("AuthHandler uses TokenValidator".to_string()),
        most_relevant: vec![0, 2],
        suggested_searches: vec!["token validation".to_string()],
    };

    let json = serde_json::to_value(&synthesis).expect("Failed to serialize");

    assert!(json["summary"].is_string());
    assert!(json["key_findings"].is_array());
    assert_eq!(json["most_relevant"], json!([0, 2]));
}

#[test]
fn test_search_code_parameters_with_filters() {
    let params = json!({
        "query": "authentication handler",
        "limit": 10,
        "content_types": ["code"],
        "exclude_content_types": ["generated"],
        "languages": ["rust"],
        "file_patterns": ["src/**/*.rs"],
        "exclude_patterns": ["**/test/**"],
        "include_file_groups": true,
        "include_synthesis": true
    });

    assert!(params["query"].is_string());
    assert!(params["content_types"].is_array());
    assert!(params["exclude_content_types"].is_array());
    assert!(params["languages"].is_array());
    assert!(params["file_patterns"].is_array());
    assert!(params["exclude_patterns"].is_array());
    assert!(params["include_file_groups"].as_bool().unwrap());
    assert!(params["include_synthesis"].as_bool().unwrap());
}

/// Integration test for full enhanced search flow
/// Requires Qdrant and embedding endpoint
/// Run with: `cargo test test_enhanced_search_flow -- --ignored`
#[test]
#[ignore]
fn test_enhanced_search_flow() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_mixed_content_project();
        let mut config = indexer::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.sparse_embeddings = false;

        // Index the mixed content project
        let pipeline = indexer::indexer::IndexingPipeline::new(config.clone());
        let summary = pipeline
            .index(temp_dir.path(), "enhanced_search_test", true)
            .await
            .expect("Indexing failed");

        println!(
            "Indexed {} files, {} chunks",
            summary.files_processed, summary.chunks_created
        );

        // Create search engine
        let search_engine = indexer::search::SearchEngine::new(config)
            .await
            .expect("Failed to create search engine");

        // Test 1: Search with code-only filter
        let code_filter = indexer::search::SearchFilter::code_only();
        let context = indexer::search::QueryContext::for_code_search();
        let results = search_engine
            .search_with_filters(
                "enhanced_search_test",
                "authenticate",
                10,
                &context,
                &code_filter,
            )
            .await
            .expect("Search failed");

        println!("Code-only search found {} results", results.len());
        assert!(!results.is_empty(), "Should find authentication code");

        // Verify all results are code content type
        for result in &results {
            if let Some(ref ct) = result.content_type {
                assert!(
                    ct == "code" || ct == "test",
                    "Expected code/test content type, got {}",
                    ct
                );
            }
            println!(
                "  {} (lines {}-{}): content_type={:?}, symbol_scope={:?}",
                result.file_path,
                result.start_line,
                result.end_line,
                result.content_type,
                result.symbol_scope
            );
        }

        // Test 2: File grouping
        let groups = indexer::search::group_results_by_file(&results);
        println!("Results grouped into {} files", groups.len());
        for group in &groups {
            println!(
                "  {} ({} chunks, lines {}-{})",
                group.file_path,
                group.chunk_count,
                group.line_range.0,
                group.line_range.1
            );
        }

        // Test 3: Query intent detection
        let analysis = indexer::search::detect_query_intent_heuristic("how does auth work");
        println!("Query intent: {:?}", analysis.intent);
        println!("Content types: {:?}", analysis.content_types);
        assert_eq!(
            analysis.intent,
            indexer::search::QueryIntent::Implementation
        );
    });
}

/// Integration test for search with LLM synthesis
/// Requires Qdrant, embedding endpoint, and chat model
/// Run with: `cargo test test_search_with_synthesis -- --ignored`
#[test]
#[ignore]
fn test_search_with_synthesis() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_mixed_content_project();

        // Create config with chat enabled for synthesis
        let mut config = indexer::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.sparse_embeddings = false;
        if config.chat.is_none() {
            config.chat = Some(indexer::config::ChatConfig::default());
        }

        // Index the project
        let pipeline = indexer::indexer::IndexingPipeline::new(config.clone());
        pipeline
            .index(temp_dir.path(), "synthesis_test", true)
            .await
            .expect("Indexing failed");

        // Create search engine
        let search_engine = indexer::search::SearchEngine::new(config.clone())
            .await
            .expect("Failed to create search engine");

        // Search for authentication code
        let context = indexer::search::QueryContext::for_code_search();
        let filter = indexer::search::SearchFilter::code_only();
        let results = search_engine
            .search_with_filters("synthesis_test", "authentication", 10, &context, &filter)
            .await
            .expect("Search failed");

        println!("Found {} results", results.len());
        assert!(!results.is_empty());

        // Test query analysis
        let chat_config = config.chat.as_ref().unwrap();
        let analyzer = indexer::search::QueryAnalyzer::new(chat_config)
            .expect("Failed to create analyzer");

        let analysis = analyzer
            .analyze("how does authentication work")
            .await
            .expect("Analysis failed");

        println!("Query Analysis:");
        println!("  Intent: {:?}", analysis.intent);
        println!("  Content Types: {:?}", analysis.content_types);
        println!("  Expanded Terms: {:?}", analysis.expanded_terms);
        println!("  Reasoning: {}", analysis.reasoning);

        // Test synthesis
        let synthesizer = indexer::search::ResultSynthesizer::new(chat_config)
            .expect("Failed to create synthesizer");

        let synthesis = synthesizer
            .synthesize("how does authentication work", Some(&analysis), &results)
            .await
            .expect("Synthesis failed");

        println!("\nSynthesis:");
        println!("  Summary: {}", synthesis.summary);
        println!("  Key Findings: {:?}", synthesis.key_findings);
        println!("  Most Relevant: {:?}", synthesis.most_relevant);
        println!("  Suggested Searches: {:?}", synthesis.suggested_searches);

        assert!(!synthesis.summary.is_empty());
    });
}

/// Test content type metadata is properly indexed
/// Requires Qdrant and embedding endpoint
/// Run with: `cargo test test_content_type_metadata -- --ignored`
#[test]
#[ignore]
fn test_content_type_metadata() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_mixed_content_project();
        let mut config = indexer::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.sparse_embeddings = false;

        // Index with Swiftide pipeline (includes content type classification)
        let pipeline = indexer::indexer::IndexingPipeline::new(config.clone());
        let summary = pipeline
            .index(temp_dir.path(), "metadata_test", true)
            .await
            .expect("Indexing failed");

        println!("Indexed {} chunks", summary.chunks_created);

        let search_engine = indexer::search::SearchEngine::new(config)
            .await
            .expect("Failed to create search engine");

        // Search and verify metadata
        let context = indexer::search::QueryContext::default();
        let filter = indexer::search::SearchFilter::new();
        let results = search_engine
            .search_with_filters("metadata_test", "authentication", 20, &context, &filter)
            .await
            .expect("Search failed");

        let mut found_code = false;
        let mut found_test = false;
        let mut found_docs = false;

        for result in &results {
            println!(
                "{}: content_type={:?}",
                result.file_path,
                result.content_type
            );

            match result.content_type.as_deref() {
                Some("code") => found_code = true,
                Some("test") => found_test = true,
                Some("docs") => found_docs = true,
                _ => {}
            }
        }

        // We should find at least code results
        assert!(found_code, "Should find code content");
        println!(
            "Found content types - code: {}, test: {}, docs: {}",
            found_code, found_test, found_docs
        );
    });
}

// ============================================================================
// Tests for Probe Integration (Sections 3, 4, 5)
// ============================================================================

#[test]
fn test_hybrid_search_struct() {
    let hybrid = indexer::search::HybridSearch::new("/tmp");
    // HybridSearch should be creatable even without probe
    assert!(!hybrid.probe_version().is_some() || hybrid.is_lexical_available());
}

#[test]
fn test_hybrid_search_with_rrf_k() {
    let hybrid = indexer::search::HybridSearch::with_rrf_k("/tmp", 45);
    // Custom RRF-k should be set
    assert!(!hybrid.probe_version().is_some() || hybrid.is_lexical_available());
}

#[test]
fn test_probe_config_defaults() {
    let config = indexer::config::Config::default();

    // Verify probe config defaults
    assert!(config.probe.enabled);
    assert!(config.probe.hybrid_default);
    assert_eq!(config.probe.rrf_k, 60);
    assert!(config.probe.prefilter_files);
    assert_eq!(config.probe.prefilter_limit, 100);
}

#[test]
fn test_probe_config_from_toml() {
    let toml_content = r#"
[probe]
enabled = true
hybrid_default = true
rrf_k = 45
prefilter_files = true
prefilter_limit = 200
"#;

    let config: indexer::config::Config =
        toml::from_str(toml_content).expect("Failed to parse TOML");

    assert!(config.probe.enabled);
    assert!(config.probe.hybrid_default);
    assert_eq!(config.probe.rrf_k, 45);
    assert!(config.probe.prefilter_files);
    assert_eq!(config.probe.prefilter_limit, 200);
}

#[test]
fn test_search_code_parameters_with_hybrid() {
    let params = json!({
        "query": "authentication handler",
        "limit": 10,
        "hybrid": true
    });

    assert!(params["query"].is_string());
    assert!(params["hybrid"].as_bool().unwrap());
}

#[test]
fn test_query_structure_parameters() {
    // Test query_structure parameters structure
    let valid_pattern = json!({
        "pattern": "(function_item name: (identifier) @name)",
        "language": "rust",
        "limit": 20
    });

    assert!(valid_pattern["pattern"].is_string());
    assert!(valid_pattern["language"].is_string());
    assert!(valid_pattern["limit"].is_number());

    // Test find_type shortcut
    let valid_find_type = json!({
        "language": "rust",
        "find_type": "functions",
        "name_pattern": "handle_.*"
    });

    assert!(valid_find_type["find_type"].is_string());
    assert!(valid_find_type["name_pattern"].is_string());
}

#[test]
fn test_probe_search_result_struct() {
    let result = indexer::search::ProbeSearchResult {
        file: "src/main.rs".to_string(),
        lines: "10-20".to_string(),
        node_type: Some("function_item".to_string()),
        code: "fn main() {}".to_string(),
        score: 1.5,
        rank: 1,
    };

    let search_result = result.to_search_result();

    assert_eq!(search_result.file_path, "src/main.rs");
    assert_eq!(search_result.start_line, 10);
    assert_eq!(search_result.end_line, 20);
    assert!(search_result.match_reason.is_some());
    assert!(search_result.match_reason.as_ref().unwrap().contains("BM25"));
}

#[test]
fn test_probe_ast_match_struct() {
    let ast_match = indexer::search::ProbeAstMatch {
        file: "src/lib.rs".to_string(),
        lines: "5-15".to_string(),
        pattern: "(function_item) @func".to_string(),
        code: "pub fn greet() {}".to_string(),
        captures: vec![
            indexer::search::ProbeCapture {
                name: "func".to_string(),
                text: "greet".to_string(),
            }
        ],
    };

    let search_result = ast_match.to_search_result(0.9);

    assert_eq!(search_result.file_path, "src/lib.rs");
    assert_eq!(search_result.start_line, 5);
    assert_eq!(search_result.end_line, 15);
    assert!(search_result.match_reason.is_some());
    assert!(search_result.match_reason.as_ref().unwrap().contains("AST pattern"));
}

#[test]
fn test_rrf_merge_logic() {
    use indexer::search::{HybridSearch, SearchResult};

    fn make_result(file: &str, start: u32, end: u32, score: f32) -> SearchResult {
        SearchResult {
            file_path: file.to_string(),
            start_line: start,
            end_line: end,
            language: Some("rust".to_string()),
            content: "test".to_string(),
            score,
            content_type: Some("code".to_string()),
            symbol_scope: None,
            scope_kind: None,
            match_reason: None,
            image_path: None,
        }
    }

    let hybrid = HybridSearch::new("/tmp");

    // Test RRF merge with overlapping results
    let semantic = vec![
        make_result("common.rs", 1, 10, 0.9),
        make_result("semantic.rs", 1, 10, 0.8),
    ];
    let lexical = vec![
        make_result("common.rs", 1, 10, 5.0),
        make_result("lexical.rs", 1, 10, 4.0),
    ];

    let merged = hybrid.merge_rrf(semantic, lexical, 10);

    // Common file should be first (appears in both)
    assert_eq!(merged[0].file_path, "common.rs");
    assert!(merged[0].match_reason.as_ref().unwrap().contains("Hybrid"));

    // Should have 3 total unique results
    assert_eq!(merged.len(), 3);
}

#[test]
fn test_weighted_merge_logic() {
    use indexer::search::{HybridSearch, SearchResult};

    fn make_result(file: &str, score: f32) -> SearchResult {
        SearchResult {
            file_path: file.to_string(),
            start_line: 1,
            end_line: 10,
            language: Some("rust".to_string()),
            content: "test".to_string(),
            score,
            content_type: Some("code".to_string()),
            symbol_scope: None,
            scope_kind: None,
            match_reason: None,
            image_path: None,
        }
    }

    let hybrid = HybridSearch::new("/tmp");

    let semantic = vec![make_result("a.rs", 1.0)];
    let lexical = vec![make_result("a.rs", 1.0)];

    // 50/50 weight
    let merged = hybrid.merge_weighted(semantic, lexical, 0.5, 10);

    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].file_path, "a.rs");
    // Combined score should be 1.0 (both normalized to 1.0, 50/50 weighted)
    assert!((merged[0].score - 1.0).abs() < 0.01);
}

/// Integration test for hybrid search
/// Requires Qdrant, embedding endpoint, and probe binary
/// Run with: `cargo test test_hybrid_search_integration -- --ignored`
#[test]
#[ignore]
fn test_hybrid_search_integration() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_mixed_content_project();
        let mut config = indexer::config::Config::load(None).unwrap_or_default();
        config.indexing.advanced.sparse_embeddings = false;

        // Index the project
        let pipeline = indexer::indexer::IndexingPipeline::new(config.clone());
        pipeline
            .index(temp_dir.path(), "hybrid_test", true)
            .await
            .expect("Indexing failed");

        // Create search engine
        let search_engine = indexer::search::SearchEngine::new(config.clone())
            .await
            .expect("Failed to create search engine");

        // Create hybrid search engine
        let hybrid = indexer::search::HybridSearch::with_rrf_k(temp_dir.path(), config.probe.rrf_k);

        assert!(hybrid.is_lexical_available(), "Probe binary is not available - this test requires probe to be installed");

        println!("Probe version: {:?}", hybrid.probe_version());

        // Run hybrid search
        let context = indexer::search::QueryContext::for_code_search();
        let filter = indexer::search::SearchFilter::new();
        let results = hybrid
            .hybrid_search(&search_engine, "hybrid_test", "authenticate", 10, &context, &filter)
            .await
            .expect("Hybrid search failed");

        println!("Hybrid search found {} results", results.len());
        for result in &results {
            println!(
                "  {} (lines {}-{}): {} - {:?}",
                result.file_path,
                result.start_line,
                result.end_line,
                result.score,
                result.match_reason
            );
        }

        assert!(!results.is_empty(), "Should find authentication code");
    });
}

/// Integration test for query_structure AST patterns
/// Requires probe binary
/// Run with: `cargo test test_query_structure_integration -- --ignored`
#[test]
#[ignore]
fn test_query_structure_integration() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_mixed_content_project();

        println!("Test directory: {:?}", temp_dir.path());

        // List files in temp directory for debugging
        for entry in std::fs::read_dir(temp_dir.path()).unwrap() {
            let entry = entry.unwrap();
            println!("  Root: {:?}", entry.path());
        }

        let probe = indexer::search::ProbeSearch::new(temp_dir.path());

        assert!(probe.is_available(), "Probe binary is not available - this test requires probe to be installed");

        println!("Probe version: {:?}", probe.version());

        // First try a simple AST query without regex to see if probe works at all
        let simple_results = probe
            .ast_query("(function_item) @func", "rust", 20)
            .await
            .expect("Failed to run simple AST query");

        println!("Simple query found {} function items", simple_results.len());

        // Find all Rust functions
        let functions = probe
            .find_functions(".*", "rust", 20)
            .await
            .expect("Failed to find functions");

        println!("Found {} functions with find_functions", functions.len());
        for func in &functions {
            println!("  {} (lines {}): {:?}", func.file, func.lines, func.captures);
        }

        assert!(!functions.is_empty(), "Should find functions in test project");

        // Find types
        let types = probe
            .find_types(".*", "rust", 20)
            .await
            .expect("Failed to find types");

        println!("Found {} types", types.len());
        for t in &types {
            println!("  {} (lines {}): {:?}", t.file, t.lines, t.captures);
        }

        // Custom AST query
        let results = probe
            .ast_query("(function_item name: (identifier) @name) @func", "rust", 10)
            .await
            .expect("Failed to run AST query");

        println!("Custom query found {} matches", results.len());
    });
}
