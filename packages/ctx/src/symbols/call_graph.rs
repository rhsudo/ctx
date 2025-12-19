//! Call graph analysis for code intelligence
//!
//! This module provides call graph extraction and querying:
//! - Extract function/method calls from code
//! - Build caller/callee relationships
//! - Support depth-limited call chain traversal

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;

/// A function/method call site
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct CallSite {
    /// The name of the called function/method
    pub callee: String,
    /// File path where the call occurs
    pub file_path: String,
    /// Line number of the call
    pub line: u32,
}

/// A node in the call graph result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallGraphNode {
    /// Symbol name
    pub name: String,
    /// Qualified name if available
    pub qualified_name: Option<String>,
    /// File path
    pub file_path: String,
    /// Line number
    pub line: u32,
    /// Children (callees or callers depending on direction)
    pub children: Vec<CallGraphNode>,
    /// Depth in the call chain (0 = root)
    pub depth: u32,
}

/// Direction of call graph traversal
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CallDirection {
    /// Find what calls this symbol (callers)
    Callers,
    /// Find what this symbol calls (callees)
    Callees,
    /// Find both callers and callees
    Both,
}

impl std::fmt::Display for CallDirection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallDirection::Callers => write!(f, "callers"),
            CallDirection::Callees => write!(f, "callees"),
            CallDirection::Both => write!(f, "both"),
        }
    }
}

impl CallDirection {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "callers" => Some(CallDirection::Callers),
            "callees" => Some(CallDirection::Callees),
            "both" => Some(CallDirection::Both),
            _ => None,
        }
    }
}

/// Extracts function calls from source code
#[derive(Clone)]
pub struct CallExtractor {
    min_name_length: usize,
}

impl Default for CallExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl CallExtractor {
    pub fn new() -> Self {
        Self { min_name_length: 2 }
    }

    /// Extract function calls from a code chunk
    pub fn extract_calls(
        &self,
        content: &str,
        file_path: &Path,
        start_line_offset: u32,
    ) -> Vec<CallSite> {
        let extension = file_path.extension().and_then(|e| e.to_str()).unwrap_or("");

        match extension {
            "rs" => self.extract_rust_calls(content, file_path, start_line_offset),
            "py" => self.extract_python_calls(content, file_path, start_line_offset),
            "ts" | "tsx" | "js" | "jsx" => {
                self.extract_typescript_calls(content, file_path, start_line_offset)
            }
            "go" => self.extract_go_calls(content, file_path, start_line_offset),
            "java" => self.extract_java_calls(content, file_path, start_line_offset),
            _ => vec![],
        }
    }

    fn extract_rust_calls(&self, content: &str, file_path: &Path, offset: u32) -> Vec<CallSite> {
        let mut calls = HashSet::new();
        let file_path_str = file_path.to_string_lossy().to_string();

        for (line_num, line) in content.lines().enumerate() {
            let absolute_line = offset + line_num as u32 + 1;
            let trimmed = line.trim();

            // Skip definition lines
            if trimmed.starts_with("fn ")
                || trimmed.starts_with("pub fn ")
                || trimmed.starts_with("async fn ")
                || trimmed.starts_with("pub async fn ")
                || trimmed.starts_with("//")
                || trimmed.starts_with("struct ")
                || trimmed.starts_with("enum ")
                || trimmed.starts_with("trait ")
                || trimmed.starts_with("impl ")
                || trimmed.starts_with("use ")
                || trimmed.starts_with("mod ")
            {
                continue;
            }

            // Find function calls: identifier( or identifier::(
            for call in self.find_function_calls(line) {
                if call.len() >= self.min_name_length {
                    calls.insert(CallSite {
                        callee: call,
                        file_path: file_path_str.clone(),
                        line: absolute_line,
                    });
                }
            }
        }

        calls.into_iter().collect()
    }

    fn extract_python_calls(&self, content: &str, file_path: &Path, offset: u32) -> Vec<CallSite> {
        let mut calls = HashSet::new();
        let file_path_str = file_path.to_string_lossy().to_string();

        for (line_num, line) in content.lines().enumerate() {
            let absolute_line = offset + line_num as u32 + 1;
            let trimmed = line.trim();

            // Skip definition lines
            if trimmed.starts_with("def ")
                || trimmed.starts_with("async def ")
                || trimmed.starts_with("class ")
                || trimmed.starts_with("#")
                || trimmed.starts_with("import ")
                || trimmed.starts_with("from ")
            {
                continue;
            }

            for call in self.find_function_calls(line) {
                if call.len() >= self.min_name_length {
                    calls.insert(CallSite {
                        callee: call,
                        file_path: file_path_str.clone(),
                        line: absolute_line,
                    });
                }
            }
        }

        calls.into_iter().collect()
    }

    fn extract_typescript_calls(
        &self,
        content: &str,
        file_path: &Path,
        offset: u32,
    ) -> Vec<CallSite> {
        let mut calls = HashSet::new();
        let file_path_str = file_path.to_string_lossy().to_string();

        for (line_num, line) in content.lines().enumerate() {
            let absolute_line = offset + line_num as u32 + 1;
            let trimmed = line.trim();

            // Skip definition lines
            if trimmed.starts_with("function ")
                || trimmed.starts_with("async function ")
                || trimmed.starts_with("class ")
                || trimmed.starts_with("interface ")
                || trimmed.starts_with("type ")
                || trimmed.starts_with("//")
                || trimmed.starts_with("import ")
                || trimmed.starts_with("export function ")
                || trimmed.starts_with("export async function ")
                || trimmed.starts_with("export class ")
                || trimmed.starts_with("export interface ")
                || trimmed.starts_with("export type ")
            {
                continue;
            }

            for call in self.find_function_calls(line) {
                if call.len() >= self.min_name_length {
                    calls.insert(CallSite {
                        callee: call,
                        file_path: file_path_str.clone(),
                        line: absolute_line,
                    });
                }
            }
        }

        calls.into_iter().collect()
    }

    fn extract_go_calls(&self, content: &str, file_path: &Path, offset: u32) -> Vec<CallSite> {
        let mut calls = HashSet::new();
        let file_path_str = file_path.to_string_lossy().to_string();

        for (line_num, line) in content.lines().enumerate() {
            let absolute_line = offset + line_num as u32 + 1;
            let trimmed = line.trim();

            // Skip definition lines
            if trimmed.starts_with("func ")
                || trimmed.starts_with("type ")
                || trimmed.starts_with("//")
                || trimmed.starts_with("package ")
                || trimmed.starts_with("import ")
            {
                continue;
            }

            for call in self.find_function_calls(line) {
                if call.len() >= self.min_name_length {
                    calls.insert(CallSite {
                        callee: call,
                        file_path: file_path_str.clone(),
                        line: absolute_line,
                    });
                }
            }
        }

        calls.into_iter().collect()
    }

    fn extract_java_calls(&self, content: &str, file_path: &Path, offset: u32) -> Vec<CallSite> {
        let mut calls = HashSet::new();
        let file_path_str = file_path.to_string_lossy().to_string();

        for (line_num, line) in content.lines().enumerate() {
            let absolute_line = offset + line_num as u32 + 1;
            let trimmed = line.trim();

            // Skip definition lines
            if trimmed.starts_with("public ")
                || trimmed.starts_with("private ")
                || trimmed.starts_with("protected ")
                || trimmed.starts_with("class ")
                || trimmed.starts_with("interface ")
                || trimmed.starts_with("//")
                || trimmed.starts_with("import ")
                || trimmed.starts_with("package ")
            {
                // Check if it's a method call vs definition
                if !trimmed.contains("(")
                    || trimmed.ends_with('{')
                    || trimmed.ends_with(';') && trimmed.contains(" void ")
                {
                    continue;
                }
            }

            for call in self.find_function_calls(line) {
                if call.len() >= self.min_name_length {
                    calls.insert(CallSite {
                        callee: call,
                        file_path: file_path_str.clone(),
                        line: absolute_line,
                    });
                }
            }
        }

        calls.into_iter().collect()
    }

    /// Find function call patterns in a line of code
    /// Looks for patterns like: identifier( or identifier::path(
    fn find_function_calls(&self, line: &str) -> Vec<String> {
        let mut calls = vec![];
        let mut chars = line.chars().peekable();
        let mut current_token = String::new();
        let mut in_string = false;
        let mut string_char = '"';

        while let Some(c) = chars.next() {
            // Track string literals to avoid false positives
            if (c == '"' || c == '\'' || c == '`') && !in_string {
                in_string = true;
                string_char = c;
                current_token.clear();
                continue;
            }

            if in_string {
                if c == string_char {
                    in_string = false;
                }
                continue;
            }

            if c.is_alphanumeric() || c == '_' {
                current_token.push(c);
            } else if c == ':' && chars.peek() == Some(&':') {
                // Rust/C++ qualified name
                chars.next();
                current_token.push_str("::");
            } else if c == '.' {
                // Method call chain - keep the method name
                if !current_token.is_empty() {
                    current_token.clear();
                }
            } else if c == '(' && !current_token.is_empty() {
                // Found a call
                let call_name = self.extract_call_name(&current_token);
                if !call_name.is_empty()
                    && !self.is_keyword(&call_name)
                    && !self.is_builtin(&call_name)
                {
                    calls.push(call_name);
                }
                current_token.clear();
            } else {
                current_token.clear();
            }
        }

        calls
    }

    /// Extract the final function name from a qualified path
    fn extract_call_name(&self, token: &str) -> String {
        // For qualified names like Foo::bar or foo::bar::baz, take the last segment
        if token.contains("::") {
            token.split("::").last().unwrap_or(token).to_string()
        } else {
            token.to_string()
        }
    }

    /// Check if a token is a language keyword (not a function call)
    fn is_keyword(&self, name: &str) -> bool {
        matches!(
            name,
            "if" | "else"
                | "while"
                | "for"
                | "match"
                | "loop"
                | "return"
                | "break"
                | "continue"
                | "let"
                | "const"
                | "var"
                | "mut"
                | "pub"
                | "fn"
                | "struct"
                | "enum"
                | "trait"
                | "impl"
                | "mod"
                | "use"
                | "as"
                | "where"
                | "async"
                | "await"
                | "move"
                | "ref"
                | "self"
                | "Self"
                | "super"
                | "crate"
                | "dyn"
                | "type"
                | "def"
                | "class"
                | "import"
                | "from"
                | "try"
                | "except"
                | "finally"
                | "with"
                | "raise"
                | "pass"
                | "lambda"
                | "yield"
                | "global"
                | "nonlocal"
                | "function"
                | "interface"
                | "extends"
                | "implements"
                | "new"
                | "this"
                | "typeof"
                | "instanceof"
                | "delete"
                | "in"
                | "of"
                | "export"
                | "default"
                | "switch"
                | "case"
                | "throw"
                | "catch"
                | "void"
                | "null"
                | "true"
                | "false"
                | "True"
                | "False"
                | "None"
                | "nil"
                | "package"
                | "go"
                | "defer"
                | "chan"
                | "select"
                | "fallthrough"
                | "static"
                | "final"
                | "abstract"
                | "synchronized"
                | "native"
                | "volatile"
        )
    }

    /// Check if a name is a common builtin (not interesting for call graph)
    fn is_builtin(&self, name: &str) -> bool {
        matches!(
            name,
            "println"
                | "print"
                | "format"
                | "panic"
                | "assert"
                | "debug_assert"
                | "vec"
                | "String"
                | "Box"
                | "Arc"
                | "Rc"
                | "Option"
                | "Result"
                | "Some"
                | "None"
                | "Ok"
                | "Err"
                | "len"
                | "is_empty"
                | "push"
                | "pop"
                | "get"
                | "set"
                | "insert"
                | "remove"
                | "iter"
                | "map"
                | "filter"
                | "collect"
                | "fold"
                | "reduce"
                | "clone"
                | "to_string"
                | "to_owned"
                | "into"
                | "from"
                | "unwrap"
                | "expect"
                | "ok"
                | "err"
                | "is_ok"
                | "is_err"
                | "is_some"
                | "is_none"
                | "range"
                | "enumerate"
                | "zip"
                | "chain"
                | "parseInt"
                | "parseFloat"
                | "toString"
                | "valueOf"
                | "JSON"
                | "console"
                | "log"
                | "warn"
                | "error"
                | "info"
                | "debug"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_extract_rust_calls() {
        let extractor = CallExtractor::new();
        let content = r#"
fn main() {
    let result = process_data(items);
    helper_function();
    self.update_state();
    Config::load(path);
}
"#;

        let calls = extractor.extract_rust_calls(content, &PathBuf::from("main.rs"), 0);

        let call_names: Vec<&str> = calls.iter().map(|c| c.callee.as_str()).collect();
        assert!(call_names.contains(&"process_data"));
        assert!(call_names.contains(&"helper_function"));
        assert!(call_names.contains(&"update_state"));
        assert!(call_names.contains(&"load"));
    }

    #[test]
    fn test_extract_python_calls() {
        let extractor = CallExtractor::new();
        let content = r#"
def main():
    result = process_data(items)
    helper_function()
    self.update_state()
"#;

        let calls = extractor.extract_python_calls(content, &PathBuf::from("main.py"), 0);

        let call_names: Vec<&str> = calls.iter().map(|c| c.callee.as_str()).collect();
        assert!(call_names.contains(&"process_data"));
        assert!(call_names.contains(&"helper_function"));
        assert!(call_names.contains(&"update_state"));
    }

    #[test]
    fn test_extract_typescript_calls() {
        let extractor = CallExtractor::new();
        let content = r#"
function main() {
    const result = processData(items);
    helperFunction();
    this.updateState();
    await fetchData();
}
"#;

        let calls = extractor.extract_typescript_calls(content, &PathBuf::from("main.ts"), 0);

        let call_names: Vec<&str> = calls.iter().map(|c| c.callee.as_str()).collect();
        assert!(call_names.contains(&"processData"));
        assert!(call_names.contains(&"helperFunction"));
        assert!(call_names.contains(&"updateState"));
        assert!(call_names.contains(&"fetchData"));
    }

    #[test]
    fn test_skip_keywords() {
        let extractor = CallExtractor::new();
        let content = r#"
if (condition) {
    for item in items {
        match result {
            Some(x) => process(x),
        }
    }
}
"#;

        let calls = extractor.extract_rust_calls(content, &PathBuf::from("test.rs"), 0);

        let call_names: Vec<&str> = calls.iter().map(|c| c.callee.as_str()).collect();
        assert!(!call_names.contains(&"if"));
        assert!(!call_names.contains(&"for"));
        assert!(!call_names.contains(&"match"));
        assert!(call_names.contains(&"process"));
    }

    #[test]
    fn test_call_direction_from_str() {
        assert_eq!(
            CallDirection::parse("callers"),
            Some(CallDirection::Callers)
        );
        assert_eq!(
            CallDirection::parse("callees"),
            Some(CallDirection::Callees)
        );
        assert_eq!(CallDirection::parse("both"), Some(CallDirection::Both));
        assert_eq!(
            CallDirection::parse("CALLERS"),
            Some(CallDirection::Callers)
        );
        assert_eq!(CallDirection::parse("invalid"), None);
    }
}
