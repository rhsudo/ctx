//! Mock MCP client for testing
//!
//! This module provides a mock MCP client that can be used to test
//! MCP server implementations without requiring actual transport.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// A mock MCP request
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MockMcpRequest {
    pub jsonrpc: String,
    pub id: u64,
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

impl MockMcpRequest {
    /// Create a new request
    pub fn new(method: &str, params: Option<Value>) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id: 1,
            method: method.to_string(),
            params,
        }
    }

    /// Create an initialize request
    pub fn initialize() -> Self {
        Self::new(
            "initialize",
            Some(json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {
                    "name": "test-client",
                    "version": "1.0.0"
                }
            })),
        )
    }

    /// Create a list_tools request
    pub fn list_tools() -> Self {
        Self::new("tools/list", None)
    }

    /// Create a call_tool request
    pub fn call_tool(name: &str, args: Value) -> Self {
        Self::new(
            "tools/call",
            Some(json!({
                "name": name,
                "arguments": args
            })),
        )
    }
}

/// A mock MCP response
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MockMcpResponse {
    pub jsonrpc: String,
    pub id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<MockMcpError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MockMcpError {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl MockMcpResponse {
    /// Check if the response is successful
    pub fn is_success(&self) -> bool {
        self.error.is_none() && self.result.is_some()
    }

    /// Check if the response is an error
    pub fn is_error(&self) -> bool {
        self.error.is_some()
    }

    /// Get the error code if present
    pub fn error_code(&self) -> Option<i32> {
        self.error.as_ref().map(|e| e.code)
    }

    /// Get the error message if present
    pub fn error_message(&self) -> Option<&str> {
        self.error.as_ref().map(|e| e.message.as_str())
    }
}

/// Mock MCP client for testing server handlers
pub struct MockMcpClient {
    /// Request counter for generating unique IDs
    request_id: u64,
    /// History of requests made
    pub request_history: Vec<MockMcpRequest>,
    /// History of responses received
    pub response_history: Vec<MockMcpResponse>,
}

impl Default for MockMcpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl MockMcpClient {
    /// Create a new mock client
    pub fn new() -> Self {
        Self {
            request_id: 0,
            request_history: Vec::new(),
            response_history: Vec::new(),
        }
    }

    /// Get the next request ID
    fn next_id(&mut self) -> u64 {
        self.request_id += 1;
        self.request_id
    }

    /// Create an initialize request
    pub fn make_initialize_request(&mut self) -> MockMcpRequest {
        let mut req = MockMcpRequest::initialize();
        req.id = self.next_id();
        self.request_history.push(req.clone());
        req
    }

    /// Create a list_tools request
    pub fn make_list_tools_request(&mut self) -> MockMcpRequest {
        let mut req = MockMcpRequest::list_tools();
        req.id = self.next_id();
        self.request_history.push(req.clone());
        req
    }

    /// Create a call_tool request
    pub fn make_call_tool_request(&mut self, name: &str, args: Value) -> MockMcpRequest {
        let mut req = MockMcpRequest::call_tool(name, args);
        req.id = self.next_id();
        self.request_history.push(req.clone());
        req
    }

    /// Record a response
    pub fn record_response(&mut self, response: MockMcpResponse) {
        self.response_history.push(response);
    }

    /// Get the last response
    pub fn last_response(&self) -> Option<&MockMcpResponse> {
        self.response_history.last()
    }

    /// Clear history
    pub fn clear_history(&mut self) {
        self.request_history.clear();
        self.response_history.clear();
    }
}

/// Tool definition for testing
#[derive(Debug, Clone)]
pub struct ToolDefinition {
    pub name: String,
    pub description: Option<String>,
    pub input_schema: Map<String, Value>,
    pub required_params: Vec<String>,
    pub optional_params: Vec<String>,
}

impl ToolDefinition {
    /// Parse a tool from a JSON value (as returned by list_tools)
    pub fn from_json(value: &Value) -> Option<Self> {
        let name = value.get("name")?.as_str()?.to_string();
        let description = value
            .get("description")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let input_schema = value
            .get("inputSchema")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();

        let required_params = input_schema
            .get("required")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        let optional_params = input_schema
            .get("properties")
            .and_then(|v| v.as_object())
            .map(|props| {
                props
                    .keys()
                    .filter(|k| !required_params.contains(*k))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        Some(Self {
            name,
            description,
            input_schema,
            required_params,
            optional_params,
        })
    }

    /// Generate a valid test request with required params
    pub fn make_valid_request(&self) -> Value {
        let mut args = serde_json::Map::new();

        // Add required params with test values
        for param in &self.required_params {
            let param_schema = self
                .input_schema
                .get("properties")
                .and_then(|p| p.get(param));

            let value = match param_schema.and_then(|s| s.get("type")).and_then(|t| t.as_str()) {
                Some("string") => json!(format!("test_{}", param)),
                Some("integer") => json!(10),
                Some("number") => json!(1.0),
                Some("boolean") => json!(true),
                Some("array") => json!([]),
                Some("object") => json!({}),
                _ => json!("test_value"),
            };

            args.insert(param.clone(), value);
        }

        Value::Object(args)
    }

    /// Generate an invalid request missing required params
    pub fn make_invalid_request_missing_params(&self) -> Value {
        // Return empty object - missing all required params
        json!({})
    }

    /// Generate a request with wrong param types
    pub fn make_invalid_request_wrong_types(&self) -> Value {
        let mut args = serde_json::Map::new();

        // Add required params with wrong types
        for param in &self.required_params {
            let param_schema = self
                .input_schema
                .get("properties")
                .and_then(|p| p.get(param));

            // Use the opposite type
            let value = match param_schema.and_then(|s| s.get("type")).and_then(|t| t.as_str()) {
                Some("string") => json!(12345), // Should be string
                Some("integer") => json!("not_an_integer"),
                Some("number") => json!("not_a_number"),
                Some("boolean") => json!("not_a_boolean"),
                Some("array") => json!("not_an_array"),
                Some("object") => json!("not_an_object"),
                _ => json!(null),
            };

            args.insert(param.clone(), value);
        }

        Value::Object(args)
    }
}

/// Test helper to validate tool definitions
pub fn validate_tool_definition(tool: &Value) -> Result<(), String> {
    // Must have name
    if !tool.get("name").map(|n| n.is_string()).unwrap_or(false) {
        return Err("Tool missing 'name' field".to_string());
    }

    // Must have inputSchema
    if !tool
        .get("inputSchema")
        .map(|s| s.is_object())
        .unwrap_or(false)
    {
        return Err("Tool missing 'inputSchema' field".to_string());
    }

    // inputSchema should be a valid JSON schema
    let schema = tool.get("inputSchema").unwrap();
    if schema.get("type") != Some(&json!("object")) {
        return Err("inputSchema.type should be 'object'".to_string());
    }

    Ok(())
}

/// Test helper to validate tool response
pub fn validate_tool_response(response: &Value) -> Result<(), String> {
    // Should have content array
    if !response
        .get("content")
        .map(|c| c.is_array())
        .unwrap_or(false)
    {
        return Err("Response missing 'content' array".to_string());
    }

    // Each content item should have type
    if let Some(content) = response.get("content").and_then(|c| c.as_array()) {
        for (i, item) in content.iter().enumerate() {
            if !item.get("type").map(|t| t.is_string()).unwrap_or(false) {
                return Err(format!("Content item {} missing 'type' field", i));
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mock_request_initialize() {
        let req = MockMcpRequest::initialize();
        assert_eq!(req.method, "initialize");
        assert!(req.params.is_some());
    }

    #[test]
    fn test_mock_request_list_tools() {
        let req = MockMcpRequest::list_tools();
        assert_eq!(req.method, "tools/list");
    }

    #[test]
    fn test_mock_request_call_tool() {
        let req = MockMcpRequest::call_tool("search_code", json!({"query": "test"}));
        assert_eq!(req.method, "tools/call");

        let params = req.params.unwrap();
        assert_eq!(params["name"], "search_code");
        assert_eq!(params["arguments"]["query"], "test");
    }

    #[test]
    fn test_mock_client_request_ids() {
        let mut client = MockMcpClient::new();

        let req1 = client.make_list_tools_request();
        let req2 = client.make_list_tools_request();
        let req3 = client.make_call_tool_request("test", json!({}));

        assert_eq!(req1.id, 1);
        assert_eq!(req2.id, 2);
        assert_eq!(req3.id, 3);
    }

    #[test]
    fn test_tool_definition_from_json() {
        let tool_json = json!({
            "name": "search_code",
            "description": "Search the codebase",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Search query"
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Max results"
                    }
                },
                "required": ["query"]
            }
        });

        let tool = ToolDefinition::from_json(&tool_json).unwrap();
        assert_eq!(tool.name, "search_code");
        assert_eq!(tool.required_params, vec!["query"]);
        assert!(tool.optional_params.contains(&"limit".to_string()));
    }

    #[test]
    fn test_tool_definition_make_valid_request() {
        let tool_json = json!({
            "name": "search_code",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string"
                    }
                },
                "required": ["query"]
            }
        });

        let tool = ToolDefinition::from_json(&tool_json).unwrap();
        let request = tool.make_valid_request();

        assert!(request.get("query").is_some());
        assert!(request.get("query").unwrap().is_string());
    }

    #[test]
    fn test_validate_tool_definition() {
        let valid_tool = json!({
            "name": "test_tool",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        });

        assert!(validate_tool_definition(&valid_tool).is_ok());

        let invalid_tool = json!({
            "description": "Missing name"
        });

        assert!(validate_tool_definition(&invalid_tool).is_err());
    }

    #[test]
    fn test_validate_tool_response() {
        let valid_response = json!({
            "content": [
                {
                    "type": "text",
                    "text": "Result"
                }
            ]
        });

        assert!(validate_tool_response(&valid_response).is_ok());

        let invalid_response = json!({
            "data": "Missing content"
        });

        assert!(validate_tool_response(&invalid_response).is_err());
    }
}
