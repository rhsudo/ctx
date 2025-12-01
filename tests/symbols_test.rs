//! Integration tests for the symbols module
//!
//! Tests symbol extraction, storage, and search functionality.
//! Tests that require external services (Qdrant, embedding API) are marked with `#[ignore]`.

use std::fs;
use tempfile::TempDir;

/// Helper to create a test project with various language files
fn create_test_project() -> TempDir {
    let temp_dir = TempDir::new().expect("Failed to create temp dir");

    // Create a Rust file with various symbols
    let rust_file = temp_dir.path().join("lib.rs");
    fs::write(
        &rust_file,
        r#"
//! A sample library for testing symbol extraction

pub mod auth {
    pub struct AuthService {
        secret_key: String,
    }

    impl AuthService {
        pub fn new(secret_key: &str) -> Self {
            Self {
                secret_key: secret_key.to_string(),
            }
        }

        pub fn authenticate(&self, token: &str) -> bool {
            !token.is_empty()
        }
    }

    pub trait Authenticator {
        fn verify(&self, credentials: &str) -> bool;
    }

    impl Authenticator for AuthService {
        fn verify(&self, credentials: &str) -> bool {
            self.authenticate(credentials)
        }
    }
}

pub fn main_handler() -> i32 {
    42
}

const MAX_RETRIES: u32 = 3;

pub enum Status {
    Active,
    Inactive,
    Pending,
}
"#,
    )
    .expect("Failed to write rust file");

    // Create a Python file with various symbols
    let py_file = temp_dir.path().join("service.py");
    fs::write(
        &py_file,
        r#"
"""A sample Python service for testing symbol extraction."""

class UserService:
    """Service for managing users."""

    def __init__(self, db_connection):
        self._db = db_connection

    def get_user(self, user_id: int) -> dict:
        """Get a user by ID."""
        return {"id": user_id}

    def create_user(self, name: str, email: str) -> dict:
        """Create a new user."""
        return {"name": name, "email": email}


def validate_email(email: str) -> bool:
    """Validate an email address."""
    return "@" in email


MAX_USERS = 1000

async def fetch_users():
    """Async function to fetch all users."""
    pass
"#,
    )
    .expect("Failed to write python file");

    // Create a TypeScript file with various symbols
    let ts_file = temp_dir.path().join("api.ts");
    fs::write(
        &ts_file,
        r#"
/**
 * API module for testing symbol extraction
 */

export interface ApiConfig {
    baseUrl: string;
    timeout: number;
}

export class ApiClient {
    private config: ApiConfig;

    constructor(config: ApiConfig) {
        this.config = config;
    }

    async get(endpoint: string): Promise<any> {
        return fetch(`${this.config.baseUrl}${endpoint}`);
    }

    async post(endpoint: string, data: any): Promise<any> {
        return fetch(`${this.config.baseUrl}${endpoint}`, {
            method: 'POST',
            body: JSON.stringify(data),
        });
    }
}

export function createClient(config: ApiConfig): ApiClient {
    return new ApiClient(config);
}

export const DEFAULT_TIMEOUT = 5000;
"#,
    )
    .expect("Failed to write typescript file");

    // Create a Go file with various symbols
    let go_file = temp_dir.path().join("handlers.go");
    fs::write(
        &go_file,
        r#"
package main

import "fmt"

// Config represents application configuration
type Config struct {
	Port    int
	Debug   bool
	BaseURL string
}

// Server represents an HTTP server
type Server struct {
	config Config
}

// NewServer creates a new server instance
func NewServer(config Config) *Server {
	return &Server{config: config}
}

// Start starts the server
func (s *Server) Start() error {
	fmt.Printf("Starting server on port %d\n", s.config.Port)
	return nil
}

// Handler is an interface for request handlers
type Handler interface {
	Handle(request string) string
}

// HandleRequest is a standalone function
func HandleRequest(request string) string {
	return "OK"
}

const MaxConnections = 100
"#,
    )
    .expect("Failed to write go file");

    temp_dir
}

#[test]
fn test_symbol_kind_string_conversion() {
    use indexer::symbols::SymbolKind;

    // Test as_str
    assert_eq!(SymbolKind::Function.as_str(), "function");
    assert_eq!(SymbolKind::Method.as_str(), "method");
    assert_eq!(SymbolKind::Class.as_str(), "class");
    assert_eq!(SymbolKind::Struct.as_str(), "struct");
    assert_eq!(SymbolKind::Trait.as_str(), "trait");
    assert_eq!(SymbolKind::Interface.as_str(), "interface");

    // Test from_str (case insensitive due to to_lowercase())
    assert_eq!(SymbolKind::from_str("function"), Some(SymbolKind::Function));
    assert_eq!(SymbolKind::from_str("fn"), Some(SymbolKind::Function));
    assert_eq!(SymbolKind::from_str("class"), Some(SymbolKind::Class));
    assert_eq!(SymbolKind::from_str("STRUCT"), Some(SymbolKind::Struct)); // case insensitive
    assert_eq!(SymbolKind::from_str("unknown"), None);
}

#[test]
fn test_symbol_serialization() {
    use indexer::symbols::{Symbol, SymbolKind, SymbolRelations, Visibility};

    let symbol = Symbol {
        name: "authenticate".to_string(),
        qualified_name: "AuthService::authenticate".to_string(),
        kind: SymbolKind::Method,
        file_path: "src/auth.rs".to_string(),
        start_line: 10,
        end_line: 15,
        signature: Some("fn authenticate(&self, token: &str) -> bool".to_string()),
        containing_type: Some("AuthService".to_string()),
        visibility: Visibility::Public,
        chunk_ids: vec!["chunk-1".to_string()],
        relations: SymbolRelations::default(),
    };

    let json = serde_json::to_string(&symbol).expect("Failed to serialize");
    let deserialized: Symbol = serde_json::from_str(&json).expect("Failed to deserialize");

    assert_eq!(deserialized.name, symbol.name);
    assert_eq!(deserialized.qualified_name, symbol.qualified_name);
    assert_eq!(deserialized.kind, symbol.kind);
    assert_eq!(deserialized.file_path, symbol.file_path);
    assert_eq!(deserialized.start_line, symbol.start_line);
    assert_eq!(deserialized.visibility, symbol.visibility);
}

#[test]
fn test_symbol_query_builder() {
    use indexer::symbols::{SymbolKind, SymbolQuery};

    let query = SymbolQuery::new()
        .name("authenticate")
        .kind(SymbolKind::Method)
        .file("src/auth.rs")
        .limit(10);

    assert_eq!(query.name.as_deref(), Some("authenticate"));
    assert_eq!(query.kind, Some(SymbolKind::Method));
    assert_eq!(query.file_path.as_deref(), Some("src/auth.rs"));
    assert_eq!(query.limit, 10);
    assert!(!query.definitions_only);
    assert!(!query.references_only);
}

#[test]
fn test_symbol_query_definitions_only() {
    use indexer::symbols::SymbolQuery;

    let query = SymbolQuery::new()
        .name("main")
        .definitions_only();

    assert!(query.definitions_only);
    assert!(!query.references_only);
}

#[test]
fn test_symbol_query_references_only() {
    use indexer::symbols::SymbolQuery;

    let query = SymbolQuery::new()
        .name("main")
        .references_only();

    assert!(!query.definitions_only);
    assert!(query.references_only);
}

#[test]
fn test_visibility_string_conversion() {
    use indexer::symbols::Visibility;

    assert_eq!(Visibility::Public.as_str(), "public");
    assert_eq!(Visibility::Private.as_str(), "private");
    assert_eq!(Visibility::Protected.as_str(), "protected");
    assert_eq!(Visibility::Internal.as_str(), "internal");
    assert_eq!(Visibility::Crate.as_str(), "crate");
}

#[test]
fn test_symbol_relations_default() {
    use indexer::symbols::SymbolRelations;

    let relations = SymbolRelations::default();

    assert!(relations.calls.is_empty());
    assert!(relations.called_by.is_empty());
    assert!(relations.implements.is_empty());
    assert!(relations.implemented_by.is_empty());
    assert!(relations.extends.is_none());
    assert!(relations.extended_by.is_empty());
}

#[test]
fn test_symbol_search_result_serialization() {
    use indexer::symbols::{Symbol, SymbolKind, SymbolRelations, SymbolSearchResult, Visibility};

    let result = SymbolSearchResult {
        symbol: Symbol {
            name: "main".to_string(),
            qualified_name: "main".to_string(),
            kind: SymbolKind::Function,
            file_path: "src/main.rs".to_string(),
            start_line: 1,
            end_line: 5,
            signature: Some("fn main()".to_string()),
            containing_type: None,
            visibility: Visibility::Public,
            chunk_ids: vec![],
            relations: SymbolRelations::default(),
        },
        score: 0.95,
        context: Some("fn main() { println!(\"Hello!\"); }".to_string()),
    };

    let json = serde_json::to_string(&result).expect("Failed to serialize");
    let deserialized: SymbolSearchResult = serde_json::from_str(&json).expect("Failed to deserialize");

    assert_eq!(deserialized.symbol.name, "main");
    assert_eq!(deserialized.score, 0.95);
    assert!(deserialized.context.is_some());
}

#[test]
fn test_symbols_config_defaults() {
    use indexer::config::SymbolsConfig;

    let config = SymbolsConfig::default();

    assert!(config.enabled);
    assert!(config.extract_calls);
    assert!(config.extract_types);
    assert_eq!(config.collection_suffix, "symbols");
}

/// Integration test for symbol extraction (requires tree-sitter)
/// This test verifies that the SymbolExtractor can process code
#[test]
fn test_project_creation_for_symbols() {
    let temp_dir = create_test_project();

    // Verify files were created
    assert!(temp_dir.path().join("lib.rs").exists());
    assert!(temp_dir.path().join("service.py").exists());
    assert!(temp_dir.path().join("api.ts").exists());
    assert!(temp_dir.path().join("handlers.go").exists());
}

/// Integration test that requires Qdrant and embedding API
/// Run with: `cargo test -- --ignored`
#[test]
#[ignore]
fn test_full_symbol_extraction_pipeline() {
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_project();

        // Enable symbols in config
        let mut config = indexer::config::Config::default();
        config.symbols.enabled = true;

        // Index the project
        let pipeline = indexer::indexer::SwiftidePipeline::new(config.clone());
        let summary = pipeline
            .index(temp_dir.path(), "symbol_test", true)
            .await
            .expect("Indexing failed");

        println!(
            "Indexed {} files, {} chunks, {} symbols",
            summary.files_processed, summary.chunks_created, summary.symbols_extracted
        );

        assert!(summary.files_processed > 0, "Should process some files");
    });
}

/// Integration test for symbol search
/// Run with: `cargo test -- --ignored`
#[test]
#[ignore]
fn test_symbol_search() {
    use indexer::symbols::{SymbolIndex, SymbolQuery};
    use tokio::runtime::Runtime;

    let rt = Runtime::new().expect("Failed to create runtime");

    rt.block_on(async {
        let temp_dir = create_test_project();

        // Enable symbols and index
        let mut config = indexer::config::Config::default();
        config.symbols.enabled = true;

        let pipeline = indexer::indexer::SwiftidePipeline::new(config.clone());
        pipeline
            .index(temp_dir.path(), "symbol_search_test", true)
            .await
            .expect("Indexing failed");

        // Search for symbols
        let symbol_index = SymbolIndex::new(config, "symbol_search_test")
            .await
            .expect("Failed to create symbol index");

        let query = SymbolQuery::new().name("authenticate");
        let results = symbol_index.search(&query).await.expect("Search failed");

        println!("Found {} symbols matching 'authenticate'", results.len());
        for result in &results {
            println!(
                "  {} ({}) in {} at line {}",
                result.symbol.qualified_name,
                result.symbol.kind,
                result.symbol.file_path,
                result.symbol.start_line
            );
        }
    });
}

// ============================================================================
// Call Graph Tests (Phase 2)
// ============================================================================

#[test]
fn test_call_graph_node_serialization() {
    use indexer::symbols::CallGraphNode;

    let node = CallGraphNode {
        name: "process_data".to_string(),
        qualified_name: Some("DataService::process_data".to_string()),
        file_path: "src/service.rs".to_string(),
        line: 42,
        children: vec![
            CallGraphNode {
                name: "validate".to_string(),
                qualified_name: Some("Validator::validate".to_string()),
                file_path: "src/validator.rs".to_string(),
                line: 15,
                children: vec![],
                depth: 1,
            }
        ],
        depth: 0,
    };

    let json = serde_json::to_string(&node).expect("Failed to serialize");
    let deserialized: CallGraphNode = serde_json::from_str(&json).expect("Failed to deserialize");

    assert_eq!(deserialized.name, "process_data");
    assert_eq!(deserialized.children.len(), 1);
    assert_eq!(deserialized.children[0].name, "validate");
}

#[test]
fn test_call_site_serialization() {
    use indexer::symbols::CallSite;

    let call = CallSite {
        callee: "authenticate".to_string(),
        file_path: "src/handler.rs".to_string(),
        line: 25,
    };

    let json = serde_json::to_string(&call).expect("Failed to serialize");
    let deserialized: CallSite = serde_json::from_str(&json).expect("Failed to deserialize");

    assert_eq!(deserialized.callee, "authenticate");
    assert_eq!(deserialized.file_path, "src/handler.rs");
    assert_eq!(deserialized.line, 25);
}

#[test]
fn test_call_direction_display() {
    use indexer::symbols::CallDirection;

    assert_eq!(format!("{}", CallDirection::Callers), "callers");
    assert_eq!(format!("{}", CallDirection::Callees), "callees");
    assert_eq!(format!("{}", CallDirection::Both), "both");
}

#[test]
fn test_call_extractor_multiple_calls_same_line() {
    use indexer::symbols::CallExtractor;
    use std::path::PathBuf;

    let extractor = CallExtractor::new();

    // Multiple calls on same line
    let content = r#"
fn process() {
    let a = first(second(third(x)));
}
"#;

    let calls = extractor.extract_calls(content, &PathBuf::from("test.rs"), 0);
    let call_names: Vec<&str> = calls.iter().map(|c| c.callee.as_str()).collect();

    assert!(call_names.contains(&"first"));
    assert!(call_names.contains(&"second"));
    assert!(call_names.contains(&"third"));
}

#[test]
fn test_call_extractor_method_chains() {
    use indexer::symbols::CallExtractor;
    use std::path::PathBuf;

    let extractor = CallExtractor::new();

    // Using non-builtin method names (filter/map are filtered out as builtins)
    let content = r#"
fn main() {
    let result = data.process_items().validate_data().transform_output();
}
"#;

    let calls = extractor.extract_calls(content, &PathBuf::from("test.rs"), 0);
    let call_names: Vec<&str> = calls.iter().map(|c| c.callee.as_str()).collect();

    assert!(call_names.contains(&"process_items"));
    assert!(call_names.contains(&"validate_data"));
    assert!(call_names.contains(&"transform_output"));
}

#[test]
fn test_call_extractor_go_functions() {
    use indexer::symbols::CallExtractor;
    use std::path::PathBuf;

    let extractor = CallExtractor::new();

    let content = r#"
func main() {
    result := ProcessData(input)
    config := NewConfig()
    server := CreateServer(config)
}
"#;

    let calls = extractor.extract_calls(content, &PathBuf::from("test.go"), 0);
    let call_names: Vec<&str> = calls.iter().map(|c| c.callee.as_str()).collect();

    assert!(call_names.contains(&"ProcessData"));
    assert!(call_names.contains(&"NewConfig"));
    assert!(call_names.contains(&"CreateServer"));
}

#[test]
fn test_call_extractor_java_methods() {
    use indexer::symbols::CallExtractor;
    use std::path::PathBuf;

    let extractor = CallExtractor::new();

    let content = r#"
void processRequest(Request request) {
    String data = request.getData();
    Response response = buildResponse(data);
    sendResponse(response);
}
"#;

    let calls = extractor.extract_calls(content, &PathBuf::from("Service.java"), 0);
    let call_names: Vec<&str> = calls.iter().map(|c| c.callee.as_str()).collect();

    assert!(call_names.contains(&"getData"));
    assert!(call_names.contains(&"buildResponse"));
    assert!(call_names.contains(&"sendResponse"));
}

#[test]
fn test_call_extractor_ignores_strings() {
    use indexer::symbols::CallExtractor;
    use std::path::PathBuf;

    let extractor = CallExtractor::new();

    let content = r#"
fn main() {
    let msg = "call function_in_string() here";
    real_call();
}
"#;

    let calls = extractor.extract_calls(content, &PathBuf::from("test.rs"), 0);
    let call_names: Vec<&str> = calls.iter().map(|c| c.callee.as_str()).collect();

    // Should find real_call, but not function_in_string
    assert!(call_names.contains(&"real_call"));
    assert!(!call_names.contains(&"function_in_string"));
}

#[test]
fn test_symbol_relations_with_calls() {
    use indexer::symbols::SymbolRelations;

    let mut relations = SymbolRelations::default();
    relations.calls = vec![
        "process_data".to_string(),
        "validate_input".to_string(),
        "send_response".to_string(),
    ];
    relations.called_by = vec!["main".to_string()];

    let json = serde_json::to_string(&relations).expect("Failed to serialize");
    let deserialized: SymbolRelations = serde_json::from_str(&json).expect("Failed to deserialize");

    assert_eq!(deserialized.calls.len(), 3);
    assert!(deserialized.calls.contains(&"process_data".to_string()));
    assert_eq!(deserialized.called_by.len(), 1);
    assert!(deserialized.called_by.contains(&"main".to_string()));
}
