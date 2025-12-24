//! Tool conversion for agent
//!
//! Converts MCP tool definitions to OpenAI ChatCompletionTool format.

use crate::backend::ToolDefinition;
use serde_json::json;

/// Converts MCP tools to agent tool definitions
pub struct ToolConverter;

impl ToolConverter {
    /// Create agent tools for file operations
    pub fn create_file_tools() -> Vec<ToolDefinition> {
        vec![
            ToolDefinition {
                name: "read_file".to_string(),
                description: "Read the contents of a file".to_string(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "Path to the file to read"
                        }
                    },
                    "required": ["path"]
                }),
            },
            ToolDefinition {
                name: "write_file".to_string(),
                description: "Write content to a file, replacing its contents".to_string(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "Path to the file to write"
                        },
                        "content": {
                            "type": "string",
                            "description": "Content to write to the file"
                        }
                    },
                    "required": ["path", "content"]
                }),
            },
            ToolDefinition {
                name: "list_files".to_string(),
                description: "List files in a directory".to_string(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "Path to the directory to list"
                        },
                        "pattern": {
                            "type": "string",
                            "description": "Optional glob pattern to filter files (e.g., '*.rs')"
                        }
                    },
                    "required": ["path"]
                }),
            },
        ]
    }

    /// Create agent tools for code search
    pub fn create_search_tools() -> Vec<ToolDefinition> {
        vec![
            ToolDefinition {
                name: "search_code".to_string(),
                description: "Search for code matching a query using semantic search".to_string(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "query": {
                            "type": "string",
                            "description": "Search query to find relevant code"
                        },
                        "limit": {
                            "type": "integer",
                            "description": "Maximum number of results to return (default: 10)"
                        }
                    },
                    "required": ["query"]
                }),
            },
            ToolDefinition {
                name: "grep_code".to_string(),
                description: "Search for a pattern in files using grep-like matching".to_string(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "pattern": {
                            "type": "string",
                            "description": "Pattern to search for (supports regex)"
                        },
                        "path": {
                            "type": "string",
                            "description": "Path to search in (default: current directory)"
                        },
                        "file_pattern": {
                            "type": "string",
                            "description": "Glob pattern to filter files (e.g., '*.rs')"
                        }
                    },
                    "required": ["pattern"]
                }),
            },
        ]
    }

    /// Create agent tools for code structure analysis
    pub fn create_structure_tools() -> Vec<ToolDefinition> {
        vec![ToolDefinition {
            name: "query_structure".to_string(),
            description: "Query code structure (functions, classes, types) in a file or directory"
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Path to the file or directory to analyze"
                    },
                    "query": {
                        "type": "string",
                        "description": "Optional query to filter results (e.g., 'function', 'class')"
                    }
                },
                "required": ["path"]
            }),
        }]
    }

    /// Create agent tools for todo management
    pub fn create_todo_tools() -> Vec<ToolDefinition> {
        vec![
            ToolDefinition {
                name: "create_todo".to_string(),
                description: "Create a new todo item to track a task".to_string(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "content": {
                            "type": "string",
                            "description": "Description of the task to be done"
                        },
                        "file_path": {
                            "type": "string",
                            "description": "Optional file path this todo is related to"
                        },
                        "line_number": {
                            "type": "integer",
                            "description": "Optional line number in the file"
                        }
                    },
                    "required": ["content"]
                }),
            },
            ToolDefinition {
                name: "update_todo".to_string(),
                description: "Update an existing todo item's status or content".to_string(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "id": {
                            "type": "string",
                            "description": "ID of the todo to update"
                        },
                        "status": {
                            "type": "string",
                            "enum": ["pending", "in_progress", "completed"],
                            "description": "New status for the todo"
                        },
                        "content": {
                            "type": "string",
                            "description": "New content/description for the todo"
                        }
                    },
                    "required": ["id"]
                }),
            },
            ToolDefinition {
                name: "list_todos".to_string(),
                description: "List all todo items, optionally filtered by status".to_string(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "status": {
                            "type": "string",
                            "enum": ["pending", "in_progress", "completed"],
                            "description": "Filter todos by status (optional)"
                        }
                    }
                }),
            },
        ]
    }

    /// Get all available tools for the agent
    pub fn all_tools() -> Vec<ToolDefinition> {
        let mut tools = Vec::new();
        tools.extend(Self::create_file_tools());
        tools.extend(Self::create_search_tools());
        tools.extend(Self::create_structure_tools());
        tools.extend(Self::create_todo_tools());
        tools
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_all_tools_have_required_fields() {
        let tools = ToolConverter::all_tools();
        assert!(!tools.is_empty());

        for tool in &tools {
            assert!(!tool.name.is_empty());
            assert!(!tool.description.is_empty());
            assert!(tool.parameters.is_object());
        }
    }
}
