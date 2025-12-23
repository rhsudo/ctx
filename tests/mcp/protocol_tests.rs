//! MCP Protocol Compliance Tests
//!
//! These tests verify that the MCP server implementations comply with
//! the Model Context Protocol specification.

use serde_json::{json, Value};
use std::collections::HashSet;

/// Expected tools for the core MCP server (ctx)
pub const CORE_MCP_TOOLS: &[&str] = &["search_code", "list_files", "get_file", "query_structure"];

/// Expected tools for ctx-symbols-mcp
pub const SYMBOLS_MCP_TOOLS: &[&str] = &[
    "find_symbol",
    "find_definition",
    "find_references",
    "call_graph",
    "find_implementations",
    "type_hierarchy",
    "impact_analysis",
    "find_generic_instantiations",
];

/// Expected tools for ctx-git-mcp
pub const GIT_MCP_TOOLS: &[&str] = &["diff_analyze", "blame_search", "change_impact"];

/// Expected tools for ctx-ai-mcp
pub const AI_MCP_TOOLS: &[&str] = &["ask_codebase"];

/// Expected tools for ctx-web-mcp
pub const WEB_MCP_TOOLS: &[&str] = &["web_search", "fetch_url"];

/// Expected tools for ctx-docs-mcp
pub const DOCS_MCP_TOOLS: &[&str] = &["search_docs", "generate_docs"];

/// Tool schema validation result
#[derive(Debug)]
pub struct SchemaValidationResult {
    pub tool_name: String,
    pub is_valid: bool,
    pub errors: Vec<String>,
}

/// Validate a tool's input schema
pub fn validate_tool_schema(tool: &Value) -> SchemaValidationResult {
    let tool_name = tool
        .get("name")
        .and_then(|n| n.as_str())
        .unwrap_or("unknown")
        .to_string();

    let mut errors = Vec::new();

    // Check required fields
    if tool.get("name").is_none() {
        errors.push("Missing 'name' field".to_string());
    }

    if tool.get("inputSchema").is_none() {
        errors.push("Missing 'inputSchema' field".to_string());
    }

    // Validate inputSchema structure
    if let Some(schema) = tool.get("inputSchema") {
        if schema.get("type") != Some(&json!("object")) {
            errors.push("inputSchema.type must be 'object'".to_string());
        }

        if schema.get("properties").is_none() {
            errors.push("inputSchema missing 'properties' field".to_string());
        }

        // Validate each property has a type
        if let Some(props) = schema.get("properties").and_then(|p| p.as_object()) {
            for (prop_name, prop_schema) in props {
                if prop_schema.get("type").is_none()
                    && prop_schema.get("anyOf").is_none()
                    && prop_schema.get("oneOf").is_none()
                {
                    errors.push(format!("Property '{}' missing type definition", prop_name));
                }
            }
        }

        // Validate required array if present
        if let Some(required) = schema.get("required") {
            if !required.is_array() {
                errors.push("'required' field must be an array".to_string());
            } else if let Some(required_arr) = required.as_array() {
                let props = schema
                    .get("properties")
                    .and_then(|p| p.as_object())
                    .map(|p| p.keys().cloned().collect::<HashSet<_>>())
                    .unwrap_or_default();

                for req in required_arr {
                    if let Some(req_name) = req.as_str() {
                        if !props.contains(req_name) {
                            errors.push(format!(
                                "Required param '{}' not defined in properties",
                                req_name
                            ));
                        }
                    }
                }
            }
        }
    }

    SchemaValidationResult {
        tool_name,
        is_valid: errors.is_empty(),
        errors,
    }
}

/// Test case for tool invocation
#[derive(Debug, Clone)]
pub struct ToolTestCase {
    pub name: String,
    pub description: String,
    pub input: Value,
    pub expected_success: bool,
    pub expected_error_contains: Option<String>,
}

impl ToolTestCase {
    /// Create a test case for valid input
    pub fn valid(name: &str, description: &str, input: Value) -> Self {
        Self {
            name: name.to_string(),
            description: description.to_string(),
            input,
            expected_success: true,
            expected_error_contains: None,
        }
    }

    /// Create a test case for invalid input
    pub fn invalid(name: &str, description: &str, input: Value, error_contains: &str) -> Self {
        Self {
            name: name.to_string(),
            description: description.to_string(),
            input,
            expected_success: false,
            expected_error_contains: Some(error_contains.to_string()),
        }
    }
}

/// Generate test cases for search_code tool
pub fn search_code_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "search_code",
            "Valid query with defaults",
            json!({"query": "authentication handler"}),
        ),
        ToolTestCase::valid(
            "search_code",
            "Valid query with limit",
            json!({"query": "function", "limit": 5}),
        ),
        ToolTestCase::valid(
            "search_code",
            "Valid query with hybrid disabled",
            json!({"query": "test", "hybrid": false}),
        ),
        ToolTestCase::invalid(
            "search_code",
            "Missing required query",
            json!({}),
            "query",
        ),
        ToolTestCase::invalid(
            "search_code",
            "Empty query",
            json!({"query": ""}),
            "query",
        ),
    ]
}

/// Generate test cases for get_file tool
pub fn get_file_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid("get_file", "Valid path", json!({"path": "src/main.rs"})),
        ToolTestCase::valid(
            "get_file",
            "Valid path with line range",
            json!({"path": "src/main.rs", "start_line": 1, "end_line": 10}),
        ),
        ToolTestCase::invalid("get_file", "Missing required path", json!({}), "path"),
        ToolTestCase::invalid(
            "get_file",
            "Path traversal attempt",
            json!({"path": "../../../etc/passwd"}),
            "outside",
        ),
    ]
}

/// Generate test cases for list_files tool
pub fn list_files_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid("list_files", "No pattern (list all)", json!({})),
        ToolTestCase::valid(
            "list_files",
            "Glob pattern",
            json!({"pattern": "*.rs"}),
        ),
        ToolTestCase::valid(
            "list_files",
            "Recursive glob",
            json!({"pattern": "**/*.rs"}),
        ),
    ]
}

/// Generate test cases for query_structure tool
pub fn query_structure_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "query_structure",
            "Valid Rust function pattern",
            json!({
                "pattern": "fn $NAME($$$PARAMS) $$$",
                "language": "rust"
            }),
        ),
        ToolTestCase::valid(
            "query_structure",
            "Valid with limit",
            json!({
                "pattern": "fn $NAME($$$PARAMS) $$$",
                "language": "rust",
                "limit": 5
            }),
        ),
        ToolTestCase::invalid(
            "query_structure",
            "Missing pattern",
            json!({"language": "rust"}),
            "pattern",
        ),
        ToolTestCase::invalid(
            "query_structure",
            "Missing language",
            json!({"pattern": "fn $NAME()"}),
            "language",
        ),
    ]
}

/// Generate test cases for find_symbol tool
pub fn find_symbol_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "find_symbol",
            "Valid symbol name",
            json!({"name": "authenticate"}),
        ),
        ToolTestCase::valid(
            "find_symbol",
            "With kind filter",
            json!({"name": "User", "kind": "struct"}),
        ),
        ToolTestCase::valid(
            "find_symbol",
            "With file filter",
            json!({"name": "test", "file": "src/auth.rs"}),
        ),
        ToolTestCase::invalid("find_symbol", "Missing name", json!({}), "name"),
    ]
}

/// Generate test cases for diff_analyze tool
pub fn diff_analyze_test_cases() -> Vec<ToolTestCase> {
    vec![
        ToolTestCase::valid(
            "diff_analyze",
            "Valid git range",
            json!({"range": "HEAD~5..HEAD"}),
        ),
        ToolTestCase::valid(
            "diff_analyze",
            "Branch comparison",
            json!({"range": "main..feature"}),
        ),
        ToolTestCase::valid(
            "diff_analyze",
            "Files only mode",
            json!({"range": "HEAD~1", "files_only": true}),
        ),
        ToolTestCase::invalid("diff_analyze", "Missing range", json!({}), "range"),
    ]
}

/// Validate tool list response format
pub fn validate_list_tools_response(response: &Value) -> Result<Vec<Value>, String> {
    // Should have tools array
    let tools = response
        .get("tools")
        .and_then(|t| t.as_array())
        .ok_or("Response missing 'tools' array")?;

    // Validate each tool
    let mut tool_errors = Vec::new();
    for tool in tools {
        let validation = validate_tool_schema(tool);
        if !validation.is_valid {
            tool_errors.push(format!(
                "Tool '{}' schema errors: {:?}",
                validation.tool_name, validation.errors
            ));
        }
    }

    if !tool_errors.is_empty() {
        return Err(tool_errors.join("\n"));
    }

    Ok(tools.clone())
}

/// Validate call_tool response format
pub fn validate_call_tool_response(response: &Value, is_error: bool) -> Result<(), String> {
    if is_error {
        // Error responses may have isError: true
        if response.get("isError") == Some(&json!(true)) {
            // This is valid error format
            return Ok(());
        }
    }

    // Should have content array
    let content = response
        .get("content")
        .and_then(|c| c.as_array())
        .ok_or("Response missing 'content' array")?;

    // Each content item should have type
    for (i, item) in content.iter().enumerate() {
        let item_type = item
            .get("type")
            .and_then(|t| t.as_str())
            .ok_or(format!("Content item {} missing 'type'", i))?;

        // Validate based on type
        match item_type {
            "text" => {
                if item.get("text").is_none() {
                    return Err(format!("Text content item {} missing 'text' field", i));
                }
            }
            "image" => {
                if item.get("data").is_none() && item.get("url").is_none() {
                    return Err(format!(
                        "Image content item {} missing 'data' or 'url' field",
                        i
                    ));
                }
            }
            "resource" => {
                if item.get("resource").is_none() {
                    return Err(format!(
                        "Resource content item {} missing 'resource' field",
                        i
                    ));
                }
            }
            _ => {
                // Unknown type - might be valid extension
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_tool_schema_valid() {
        let tool = json!({
            "name": "search_code",
            "description": "Search code",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Search query"
                    }
                },
                "required": ["query"]
            }
        });

        let result = validate_tool_schema(&tool);
        assert!(result.is_valid, "Errors: {:?}", result.errors);
    }

    #[test]
    fn test_validate_tool_schema_missing_name() {
        let tool = json!({
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        });

        let result = validate_tool_schema(&tool);
        assert!(!result.is_valid);
        assert!(result.errors.iter().any(|e| e.contains("name")));
    }

    #[test]
    fn test_validate_tool_schema_missing_schema() {
        let tool = json!({
            "name": "test_tool"
        });

        let result = validate_tool_schema(&tool);
        assert!(!result.is_valid);
        assert!(result.errors.iter().any(|e| e.contains("inputSchema")));
    }

    #[test]
    fn test_validate_tool_schema_invalid_required() {
        let tool = json!({
            "name": "test_tool",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "existing": {"type": "string"}
                },
                "required": ["nonexistent"]
            }
        });

        let result = validate_tool_schema(&tool);
        assert!(!result.is_valid);
        assert!(result.errors.iter().any(|e| e.contains("nonexistent")));
    }

    #[test]
    fn test_validate_list_tools_response() {
        let response = json!({
            "tools": [
                {
                    "name": "search_code",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "query": {"type": "string"}
                        }
                    }
                }
            ]
        });

        let result = validate_list_tools_response(&response);
        assert!(result.is_ok());
    }

    #[test]
    fn test_validate_call_tool_response_text() {
        let response = json!({
            "content": [
                {
                    "type": "text",
                    "text": "Search results..."
                }
            ]
        });

        let result = validate_call_tool_response(&response, false);
        assert!(result.is_ok());
    }

    #[test]
    fn test_validate_call_tool_response_error() {
        let response = json!({
            "isError": true,
            "content": [
                {
                    "type": "text",
                    "text": "Error: Invalid parameter"
                }
            ]
        });

        let result = validate_call_tool_response(&response, true);
        assert!(result.is_ok());
    }

    #[test]
    fn test_search_code_test_cases() {
        let cases = search_code_test_cases();
        assert!(!cases.is_empty());

        // Should have both valid and invalid cases
        assert!(cases.iter().any(|c| c.expected_success));
        assert!(cases.iter().any(|c| !c.expected_success));
    }

    #[test]
    fn test_get_file_test_cases() {
        let cases = get_file_test_cases();
        assert!(!cases.is_empty());

        // Should have both valid and invalid cases
        assert!(cases.iter().any(|c| c.expected_success));
        assert!(cases.iter().any(|c| !c.expected_success));
    }

    #[test]
    fn test_all_core_tools_have_test_cases() {
        let all_test_cases: Vec<ToolTestCase> = vec![
            search_code_test_cases(),
            get_file_test_cases(),
            list_files_test_cases(),
            query_structure_test_cases(),
        ]
        .into_iter()
        .flatten()
        .collect();

        for tool_name in CORE_MCP_TOOLS {
            assert!(
                all_test_cases.iter().any(|tc| tc.name == *tool_name),
                "Missing test cases for tool: {}",
                tool_name
            );
        }
    }
}
