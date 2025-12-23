//! Individual MCP Tool Tests
//!
//! Tests for each MCP tool across all server types.

use super::mock_client::{ToolDefinition, MockMcpClient};
use super::protocol_tests::*;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Test registry for all MCP tools across servers
pub struct ToolTestRegistry {
    /// Map of server name to list of expected tools
    pub servers: HashMap<String, Vec<&'static str>>,
    /// Map of tool name to test cases
    pub test_cases: HashMap<String, Vec<ToolTestCase>>,
}

impl Default for ToolTestRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolTestRegistry {
    pub fn new() -> Self {
        let mut servers = HashMap::new();
        servers.insert("ctx".to_string(), CORE_MCP_TOOLS.to_vec());
        servers.insert("ctx-symbols-mcp".to_string(), SYMBOLS_MCP_TOOLS.to_vec());
        servers.insert("ctx-git-mcp".to_string(), GIT_MCP_TOOLS.to_vec());
        servers.insert("ctx-ai-mcp".to_string(), AI_MCP_TOOLS.to_vec());
        servers.insert("ctx-web-mcp".to_string(), WEB_MCP_TOOLS.to_vec());
        servers.insert("ctx-docs-mcp".to_string(), DOCS_MCP_TOOLS.to_vec());

        let mut test_cases = HashMap::new();

        // Core MCP tools
        test_cases.insert("search_code".to_string(), search_code_test_cases());
        test_cases.insert("get_file".to_string(), get_file_test_cases());
        test_cases.insert("list_files".to_string(), list_files_test_cases());
        test_cases.insert("query_structure".to_string(), query_structure_test_cases());

        // Symbol tools
        test_cases.insert("find_symbol".to_string(), find_symbol_test_cases());
        test_cases.insert("find_definition".to_string(), find_definition_test_cases());
        test_cases.insert("find_references".to_string(), find_references_test_cases());
        test_cases.insert("call_graph".to_string(), call_graph_test_cases());
        test_cases.insert(
            "find_implementations".to_string(),
            find_implementations_test_cases(),
        );
        test_cases.insert("type_hierarchy".to_string(), type_hierarchy_test_cases());
        test_cases.insert("impact_analysis".to_string(), impact_analysis_test_cases());
        test_cases.insert(
            "find_generic_instantiations".to_string(),
            find_generic_instantiations_test_cases(),
        );

        // Git tools
        test_cases.insert("diff_analyze".to_string(), diff_analyze_test_cases());
        test_cases.insert("blame_search".to_string(), blame_search_test_cases());
        test_cases.insert("change_impact".to_string(), change_impact_test_cases());

        // AI tools
        test_cases.insert("ask_codebase".to_string(), ask_codebase_test_cases());

        // Web tools
        test_cases.insert("web_search".to_string(), web_search_test_cases());
        test_cases.insert("fetch_url".to_string(), fetch_url_test_cases());

        // Docs tools
        test_cases.insert("search_docs".to_string(), search_docs_test_cases());
        test_cases.insert("generate_docs".to_string(), generate_docs_test_cases());

        Self {
            servers,
            test_cases,
        }
    }

    /// Get test cases for a specific tool
    pub fn get_test_cases(&self, tool_name: &str) -> Option<&Vec<ToolTestCase>> {
        self.test_cases.get(tool_name)
    }

    /// Get all tools for a server
    pub fn get_server_tools(&self, server_name: &str) -> Option<&Vec<&'static str>> {
        self.servers.get(server_name)
    }

    /// Count total test cases
    pub fn total_test_cases(&self) -> usize {
        self.test_cases.values().map(|v| v.len()).sum()
    }
}

// ============================================================================
// Additional test case generators for symbols tools
// ============================================================================

fn find_definition_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "find_definition",
            "Valid symbol name",
            json!({"name": "authenticate"}),
        ),
        ToolTestCase::valid(
            "find_definition",
            "With index",
            json!({"name": "User", "index": "my-project"}),
        ),
        ToolTestCase::invalid("find_definition", "Missing name", json!({}), "name"),
    ]
}

fn find_references_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "find_references",
            "Valid symbol name",
            json!({"name": "Config"}),
        ),
        ToolTestCase::valid(
            "find_references",
            "With limit",
            json!({"name": "Config", "limit": 20}),
        ),
        ToolTestCase::invalid("find_references", "Missing name", json!({}), "name"),
    ]
}

fn call_graph_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "call_graph",
            "Valid function name",
            json!({"name": "process_request"}),
        ),
        ToolTestCase::valid(
            "call_graph",
            "Callers only",
            json!({"name": "authenticate", "direction": "callers"}),
        ),
        ToolTestCase::valid(
            "call_graph",
            "Callees only",
            json!({"name": "authenticate", "direction": "callees"}),
        ),
        ToolTestCase::valid(
            "call_graph",
            "With depth",
            json!({"name": "main", "depth": 3}),
        ),
        ToolTestCase::invalid("call_graph", "Missing name", json!({}), "name"),
    ]
}

fn find_implementations_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "find_implementations",
            "Valid trait name",
            json!({"name": "Iterator"}),
        ),
        ToolTestCase::valid(
            "find_implementations",
            "With limit",
            json!({"name": "Display", "limit": 100}),
        ),
        ToolTestCase::invalid("find_implementations", "Missing name", json!({}), "name"),
    ]
}

fn type_hierarchy_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "type_hierarchy",
            "Valid type name",
            json!({"name": "AuthHandler"}),
        ),
        ToolTestCase::valid(
            "type_hierarchy",
            "Supertypes only",
            json!({"name": "Vec", "direction": "supertypes"}),
        ),
        ToolTestCase::valid(
            "type_hierarchy",
            "Subtypes only",
            json!({"name": "Error", "direction": "subtypes"}),
        ),
        ToolTestCase::invalid("type_hierarchy", "Missing name", json!({}), "name"),
    ]
}

fn impact_analysis_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "impact_analysis",
            "Valid symbol name",
            json!({"name": "DatabaseConnection"}),
        ),
        ToolTestCase::valid(
            "impact_analysis",
            "With depth",
            json!({"name": "Config", "depth": 5}),
        ),
        ToolTestCase::invalid("impact_analysis", "Missing name", json!({}), "name"),
    ]
}

fn find_generic_instantiations_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "find_generic_instantiations",
            "Valid generic type",
            json!({"type": "Vec"}),
        ),
        ToolTestCase::valid(
            "find_generic_instantiations",
            "With limit",
            json!({"type": "Option", "limit": 50}),
        ),
        ToolTestCase::invalid(
            "find_generic_instantiations",
            "Missing type",
            json!({}),
            "type",
        ),
    ]
}

// ============================================================================
// Additional test case generators for git tools
// ============================================================================

fn blame_search_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "blame_search",
            "Valid query",
            json!({"query": "fix authentication bug"}),
        ),
        ToolTestCase::valid(
            "blame_search",
            "With files filter",
            json!({"query": "refactor", "files": ["src/auth.rs", "src/login.rs"]}),
        ),
        ToolTestCase::valid(
            "blame_search",
            "With limit",
            json!({"query": "update", "limit": 10}),
        ),
        ToolTestCase::invalid("blame_search", "Missing query", json!({}), "query"),
    ]
}

fn change_impact_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "change_impact",
            "Valid file path",
            json!({"file": "src/auth.rs"}),
        ),
        ToolTestCase::valid(
            "change_impact",
            "With transitive",
            json!({"file": "src/lib.rs", "transitive": true}),
        ),
        ToolTestCase::invalid("change_impact", "Missing file", json!({}), "file"),
    ]
}

// ============================================================================
// Additional test case generators for AI tools
// ============================================================================

fn ask_codebase_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "ask_codebase",
            "Valid question",
            json!({"question": "How does authentication work?"}),
        ),
        ToolTestCase::valid(
            "ask_codebase",
            "Technical question",
            json!({"question": "What design patterns are used in the codebase?"}),
        ),
        ToolTestCase::invalid("ask_codebase", "Missing question", json!({}), "question"),
        ToolTestCase::invalid(
            "ask_codebase",
            "Empty question",
            json!({"question": ""}),
            "question",
        ),
    ]
}

// ============================================================================
// Additional test case generators for web tools
// ============================================================================

fn web_search_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "web_search",
            "Valid query",
            json!({"query": "rust async programming"}),
        ),
        ToolTestCase::valid(
            "web_search",
            "With limit",
            json!({"query": "tokio tutorial", "limit": 5}),
        ),
        ToolTestCase::invalid("web_search", "Missing query", json!({}), "query"),
    ]
}

fn fetch_url_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "fetch_url",
            "Valid URL",
            json!({"url": "https://docs.rs/tokio/latest/tokio/"}),
        ),
        ToolTestCase::invalid("fetch_url", "Missing URL", json!({}), "url"),
        ToolTestCase::invalid(
            "fetch_url",
            "Invalid URL format",
            json!({"url": "not-a-valid-url"}),
            "url",
        ),
    ]
}

// ============================================================================
// Additional test case generators for docs tools
// ============================================================================

fn search_docs_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "search_docs",
            "Valid query",
            json!({"query": "configuration options"}),
        ),
        ToolTestCase::valid(
            "search_docs",
            "With limit",
            json!({"query": "API reference", "limit": 10}),
        ),
        ToolTestCase::invalid("search_docs", "Missing query", json!({}), "query"),
    ]
}

fn generate_docs_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "generate_docs",
            "Valid file path",
            json!({"file": "src/lib.rs"}),
        ),
        ToolTestCase::valid(
            "generate_docs",
            "With format",
            json!({"file": "src/auth.rs", "format": "markdown"}),
        ),
        ToolTestCase::invalid("generate_docs", "Missing file", json!({}), "file"),
    ]
}

// ============================================================================
// Tool response validators
// ============================================================================

/// Validate search_code response structure
pub fn validate_search_code_response(response: &Value) -> Result<(), String> {
    // Should have count
    if response.get("count").is_none() {
        return Err("Missing 'count' field".to_string());
    }

    // Should have results array
    let results = response
        .get("results")
        .and_then(|r| r.as_array())
        .ok_or("Missing 'results' array")?;

    // Validate each result
    for (i, result) in results.iter().enumerate() {
        if result.get("file").is_none() {
            return Err(format!("Result {} missing 'file' field", i));
        }
        if result.get("content").is_none() {
            return Err(format!("Result {} missing 'content' field", i));
        }
    }

    Ok(())
}

/// Validate find_symbol response structure
pub fn validate_find_symbol_response(response: &Value) -> Result<(), String> {
    // Should have symbols array
    let symbols = response
        .get("symbols")
        .and_then(|s| s.as_array())
        .ok_or("Missing 'symbols' array")?;

    // Should have count
    if response.get("count").is_none() {
        return Err("Missing 'count' field".to_string());
    }

    // Validate each symbol
    for (i, symbol) in symbols.iter().enumerate() {
        if symbol.get("name").is_none() {
            return Err(format!("Symbol {} missing 'name' field", i));
        }
        if symbol.get("kind").is_none() {
            return Err(format!("Symbol {} missing 'kind' field", i));
        }
        if symbol.get("file_path").is_none() {
            return Err(format!("Symbol {} missing 'file_path' field", i));
        }
    }

    Ok(())
}

/// Validate diff_analyze response structure
pub fn validate_diff_analyze_response(response: &Value) -> Result<(), String> {
    // Should have changed_files array
    if response.get("changed_files").is_none() {
        return Err("Missing 'changed_files' field".to_string());
    }

    // Should have totals
    if response.get("total_additions").is_none() {
        return Err("Missing 'total_additions' field".to_string());
    }
    if response.get("total_deletions").is_none() {
        return Err("Missing 'total_deletions' field".to_string());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tool_registry_creation() {
        let registry = ToolTestRegistry::new();

        // Should have all servers
        assert!(registry.servers.contains_key("ctx"));
        assert!(registry.servers.contains_key("ctx-symbols-mcp"));
        assert!(registry.servers.contains_key("ctx-git-mcp"));
    }

    #[test]
    fn test_tool_registry_test_cases() {
        let registry = ToolTestRegistry::new();

        // Should have test cases for core tools
        assert!(registry.get_test_cases("search_code").is_some());
        assert!(registry.get_test_cases("get_file").is_some());
        assert!(registry.get_test_cases("list_files").is_some());
    }

    #[test]
    fn test_total_test_cases() {
        let registry = ToolTestRegistry::new();
        let total = registry.total_test_cases();

        // Should have a reasonable number of test cases
        assert!(total > 30, "Expected more than 30 test cases, got {}", total);
    }

    #[test]
    fn test_validate_search_code_response() {
        let valid_response = json!({
            "count": 2,
            "results": [
                {
                    "file": "src/main.rs",
                    "lines": "1-10",
                    "content": "fn main() {}",
                    "score": 0.95
                }
            ]
        });

        assert!(validate_search_code_response(&valid_response).is_ok());

        let invalid_response = json!({
            "data": []
        });

        assert!(validate_search_code_response(&invalid_response).is_err());
    }

    #[test]
    fn test_validate_find_symbol_response() {
        let valid_response = json!({
            "count": 1,
            "symbols": [
                {
                    "name": "authenticate",
                    "kind": "function",
                    "file_path": "src/auth.rs",
                    "start_line": 10
                }
            ]
        });

        assert!(validate_find_symbol_response(&valid_response).is_ok());
    }

    #[test]
    fn test_validate_diff_analyze_response() {
        let valid_response = json!({
            "base_ref": "main",
            "head_ref": "feature",
            "total_additions": 100,
            "total_deletions": 50,
            "changed_files": [
                {
                    "path": "src/auth.rs",
                    "change_type": "modified",
                    "additions": 50,
                    "deletions": 20
                }
            ]
        });

        assert!(validate_diff_analyze_response(&valid_response).is_ok());
    }

    #[test]
    fn test_all_symbol_tools_have_test_cases() {
        let registry = ToolTestRegistry::new();

        for tool_name in SYMBOLS_MCP_TOOLS {
            assert!(
                registry.get_test_cases(tool_name).is_some(),
                "Missing test cases for symbol tool: {}",
                tool_name
            );
        }
    }

    #[test]
    fn test_all_git_tools_have_test_cases() {
        let registry = ToolTestRegistry::new();

        for tool_name in GIT_MCP_TOOLS {
            assert!(
                registry.get_test_cases(tool_name).is_some(),
                "Missing test cases for git tool: {}",
                tool_name
            );
        }
    }

    #[test]
    fn test_each_tool_has_valid_and_invalid_cases() {
        let registry = ToolTestRegistry::new();

        for (tool_name, cases) in &registry.test_cases {
            let has_valid = cases.iter().any(|c| c.expected_success);
            let has_invalid = cases.iter().any(|c| !c.expected_success);

            assert!(
                has_valid,
                "Tool '{}' should have at least one valid test case",
                tool_name
            );
            assert!(
                has_invalid,
                "Tool '{}' should have at least one invalid test case",
                tool_name
            );
        }
    }
}
