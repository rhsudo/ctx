//! Error parsing module for extracting structured information from error messages
//!
//! Supports parsing:
//! - Stack traces (Rust panics, Python tracebacks, JS errors, Java exceptions)
//! - Compiler errors (rustc, gcc, tsc, etc.)
//! - Log lines with timestamps and levels
//! - Falls back to natural language processing for unstructured input

use regex::Regex;
use serde::{Deserialize, Serialize};

/// Detected error type
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ErrorType {
    /// Rust panic with backtrace
    RustPanic,
    /// Rust compiler error (rustc)
    RustCompiler,
    /// Python traceback
    PythonTraceback,
    /// JavaScript/Node.js error
    JavaScriptError,
    /// Java exception stack trace
    JavaException,
    /// TypeScript compiler error (tsc)
    TypeScriptCompiler,
    /// GCC/Clang compiler error
    CCompiler,
    /// Go compiler/runtime error
    GoError,
    /// Log line with level (ERROR, WARN, etc.)
    LogLine,
    /// Natural language description (unstructured)
    NaturalLanguage,
}

/// A file location extracted from an error
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileLocation {
    pub file_path: String,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

/// A frame from a stack trace
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StackFrame {
    pub function: Option<String>,
    pub location: Option<FileLocation>,
    pub raw_line: String,
}

/// Parsed error information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedError {
    /// Detected error type
    pub error_type: ErrorType,
    /// Main error message
    pub message: String,
    /// Error code if present (e.g., E0382 for Rust)
    pub error_code: Option<String>,
    /// File locations mentioned in the error
    pub locations: Vec<FileLocation>,
    /// Stack frames if this is a stack trace
    pub stack_frames: Vec<StackFrame>,
    /// Function names mentioned
    pub functions: Vec<String>,
    /// Additional context extracted
    pub context: Vec<String>,
    /// Original raw input
    pub raw_input: String,
}

/// Parser for extracting structured information from error messages
pub struct ErrorParser {
    // Regex patterns for different error types
    rust_panic_pattern: Regex,
    rust_compiler_pattern: Regex,
    rust_location_pattern: Regex,
    python_traceback_pattern: Regex,
    python_frame_pattern: Regex,
    js_error_pattern: Regex,
    js_frame_pattern: Regex,
    java_exception_pattern: Regex,
    java_frame_pattern: Regex,
    tsc_error_pattern: Regex,
    c_compiler_pattern: Regex,
    go_panic_pattern: Regex,
    go_frame_pattern: Regex,
    log_line_pattern: Regex,
    generic_file_location_pattern: Regex,
}

impl ErrorParser {
    pub fn new() -> Self {
        Self {
            // Rust panic: "thread 'main' panicked at '...', src/main.rs:42:5"
            rust_panic_pattern: Regex::new(
                r"thread '.*' panicked at (?:'(.+?)'|(.+?)),?\s*([^:]+):(\d+)(?::(\d+))?",
            )
            .unwrap(),

            // Rust compiler: "error[E0382]: borrow of moved value"
            rust_compiler_pattern: Regex::new(r"(?m)^(error|warning)\[([A-Z]\d+)\]:\s*(.+)$")
                .unwrap(),

            // Rust location: "  --> src/main.rs:42:5"
            rust_location_pattern: Regex::new(r"-->\s*([^:]+):(\d+):(\d+)").unwrap(),

            // Python traceback header
            python_traceback_pattern: Regex::new(r"Traceback \(most recent call last\):").unwrap(),

            // Python frame: File "foo.py", line 42, in function_name
            python_frame_pattern: Regex::new(r#"File "([^"]+)", line (\d+)(?:, in (\w+))?"#)
                .unwrap(),

            // JavaScript error: "TypeError: Cannot read property 'x' of undefined"
            js_error_pattern: Regex::new(r"^(\w*Error):\s*(.+)$").unwrap(),

            // JS frame: "    at functionName (file.js:10:5)" or "    at file.js:10:5"
            js_frame_pattern: Regex::new(r"at\s+(?:(\S+)\s+\()?([^:)]+):(\d+):(\d+)\)?").unwrap(),

            // Java exception: "java.lang.NullPointerException: message"
            java_exception_pattern: Regex::new(r"^([\w.]+(?:Exception|Error)):\s*(.*)$").unwrap(),

            // Java frame: "    at com.example.Class.method(File.java:42)"
            java_frame_pattern: Regex::new(r"at\s+([\w.$]+)\(([\w.]+):(\d+)\)").unwrap(),

            // TypeScript compiler: "src/file.ts(10,5): error TS2322: Type..."
            tsc_error_pattern: Regex::new(
                r"([^(]+)\((\d+),(\d+)\):\s*(error|warning)\s+(TS\d+):\s*(.+)",
            )
            .unwrap(),

            // C compiler: "file.c:42:5: error: expected ';'"
            c_compiler_pattern: Regex::new(r"([^:]+):(\d+):(\d+):\s*(error|warning):\s*(.+)")
                .unwrap(),

            // Go panic: "panic: runtime error: index out of range"
            go_panic_pattern: Regex::new(r"^panic:\s*(.+)$").unwrap(),

            // Go frame: "    /path/to/file.go:42 +0x..."
            go_frame_pattern: Regex::new(r"^\s*(/[^\s:]+\.go):(\d+)").unwrap(),

            // Log line: "[ERROR] 2024-01-01 12:00:00 message" or "ERROR: message"
            log_line_pattern: Regex::new(
                r"(?i)^\[?(ERROR|WARN(?:ING)?|INFO|DEBUG|FATAL|CRITICAL)\]?[:\s]",
            )
            .unwrap(),

            // Generic file:line:col pattern
            generic_file_location_pattern: Regex::new(r"([/\w.-]+\.\w+):(\d+)(?::(\d+))?").unwrap(),
        }
    }

    /// Parse an error message and extract structured information
    pub fn parse(&self, input: &str) -> ParsedError {
        let trimmed = input.trim();

        // Try each parser in order of specificity
        if let Some(parsed) = self.try_parse_rust_panic(trimmed) {
            return parsed;
        }
        if let Some(parsed) = self.try_parse_rust_compiler(trimmed) {
            return parsed;
        }
        if let Some(parsed) = self.try_parse_python_traceback(trimmed) {
            return parsed;
        }
        if let Some(parsed) = self.try_parse_javascript_error(trimmed) {
            return parsed;
        }
        if let Some(parsed) = self.try_parse_java_exception(trimmed) {
            return parsed;
        }
        if let Some(parsed) = self.try_parse_typescript_compiler(trimmed) {
            return parsed;
        }
        if let Some(parsed) = self.try_parse_c_compiler(trimmed) {
            return parsed;
        }
        if let Some(parsed) = self.try_parse_go_error(trimmed) {
            return parsed;
        }
        if let Some(parsed) = self.try_parse_log_line(trimmed) {
            return parsed;
        }

        // Fall back to natural language with generic location extraction
        self.parse_natural_language(trimmed)
    }

    fn try_parse_rust_panic(&self, input: &str) -> Option<ParsedError> {
        if !input.contains("panicked at") {
            return None;
        }

        let mut message = String::new();
        let mut locations = Vec::new();
        let mut stack_frames = Vec::new();

        // Extract panic message and location
        if let Some(caps) = self.rust_panic_pattern.captures(input) {
            message = caps
                .get(1)
                .or(caps.get(2))
                .map(|m| m.as_str().to_string())
                .unwrap_or_default();

            if let (Some(file), Some(line)) = (caps.get(3), caps.get(4)) {
                locations.push(FileLocation {
                    file_path: file.as_str().to_string(),
                    line: line.as_str().parse().ok(),
                    column: caps.get(5).and_then(|c| c.as_str().parse().ok()),
                });
            }
        }

        // Parse backtrace frames
        for line in input.lines() {
            // Rust backtrace frames often have format: "  N: function_name"
            // followed by "             at path/to/file.rs:line:col"
            if line.trim().starts_with("at ") || line.contains("at /") || line.contains("at src/") {
                if let Some(caps) = self.generic_file_location_pattern.captures(line) {
                    let location = FileLocation {
                        file_path: caps
                            .get(1)
                            .map(|m| m.as_str().to_string())
                            .unwrap_or_default(),
                        line: caps.get(2).and_then(|m| m.as_str().parse().ok()),
                        column: caps.get(3).and_then(|m| m.as_str().parse().ok()),
                    };
                    stack_frames.push(StackFrame {
                        function: None,
                        location: Some(location),
                        raw_line: line.to_string(),
                    });
                }
            }
        }

        Some(ParsedError {
            error_type: ErrorType::RustPanic,
            message,
            error_code: None,
            locations,
            stack_frames,
            functions: Vec::new(),
            context: Vec::new(),
            raw_input: input.to_string(),
        })
    }

    fn try_parse_rust_compiler(&self, input: &str) -> Option<ParsedError> {
        let caps = self.rust_compiler_pattern.captures(input)?;

        let error_code = caps.get(2).map(|m| m.as_str().to_string());
        let message = caps
            .get(3)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();

        let mut locations = Vec::new();

        // Extract all file locations from "  --> file:line:col" patterns
        for caps in self.rust_location_pattern.captures_iter(input) {
            locations.push(FileLocation {
                file_path: caps
                    .get(1)
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_default(),
                line: caps.get(2).and_then(|m| m.as_str().parse().ok()),
                column: caps.get(3).and_then(|m| m.as_str().parse().ok()),
            });
        }

        // Extract context lines (lines starting with numbers for code snippets)
        let context: Vec<String> = input
            .lines()
            .filter(|line| {
                let trimmed = line.trim();
                trimmed.starts_with('|')
                    || trimmed
                        .chars()
                        .next()
                        .map(|c| c.is_ascii_digit())
                        .unwrap_or(false)
            })
            .map(|s| s.to_string())
            .collect();

        Some(ParsedError {
            error_type: ErrorType::RustCompiler,
            message,
            error_code,
            locations,
            stack_frames: Vec::new(),
            functions: Vec::new(),
            context,
            raw_input: input.to_string(),
        })
    }

    fn try_parse_python_traceback(&self, input: &str) -> Option<ParsedError> {
        if !self.python_traceback_pattern.is_match(input) {
            return None;
        }

        let mut stack_frames = Vec::new();
        let mut functions = Vec::new();
        let mut message = String::new();
        let mut locations = Vec::new();

        let lines: Vec<&str> = input.lines().collect();

        for line in &lines {
            if let Some(caps) = self.python_frame_pattern.captures(line) {
                let file_path = caps
                    .get(1)
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_default();
                let line_num = caps.get(2).and_then(|m| m.as_str().parse().ok());
                let function = caps.get(3).map(|m| m.as_str().to_string());

                let location = FileLocation {
                    file_path: file_path.clone(),
                    line: line_num,
                    column: None,
                };

                locations.push(location.clone());

                if let Some(ref func) = function {
                    functions.push(func.clone());
                }

                stack_frames.push(StackFrame {
                    function,
                    location: Some(location),
                    raw_line: line.to_string(),
                });
            }
        }

        // The last line(s) usually contain the error type and message
        // e.g., "ValueError: invalid literal for int()"
        for line in lines.iter().rev() {
            let trimmed = line.trim();
            if !trimmed.is_empty()
                && !trimmed.starts_with("File ")
                && !trimmed.starts_with("Traceback")
            {
                if message.is_empty() {
                    message = trimmed.to_string();
                }
                break;
            }
        }

        Some(ParsedError {
            error_type: ErrorType::PythonTraceback,
            message,
            error_code: None,
            locations,
            stack_frames,
            functions,
            context: Vec::new(),
            raw_input: input.to_string(),
        })
    }

    fn try_parse_javascript_error(&self, input: &str) -> Option<ParsedError> {
        // Check for common JS error patterns
        let first_line = input.lines().next()?;
        let caps = self.js_error_pattern.captures(first_line)?;

        let error_type_name = caps.get(1).map(|m| m.as_str()).unwrap_or("Error");
        let message = caps
            .get(2)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();

        let mut stack_frames = Vec::new();
        let mut locations = Vec::new();
        let mut functions = Vec::new();

        for line in input.lines().skip(1) {
            if let Some(caps) = self.js_frame_pattern.captures(line) {
                let function = caps.get(1).map(|m| m.as_str().to_string());
                let file_path = caps
                    .get(2)
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_default();
                let line_num = caps.get(3).and_then(|m| m.as_str().parse().ok());
                let col_num = caps.get(4).and_then(|m| m.as_str().parse().ok());

                let location = FileLocation {
                    file_path,
                    line: line_num,
                    column: col_num,
                };

                locations.push(location.clone());

                if let Some(ref func) = function {
                    functions.push(func.clone());
                }

                stack_frames.push(StackFrame {
                    function,
                    location: Some(location),
                    raw_line: line.to_string(),
                });
            }
        }

        // Distinguish between Node.js and browser errors
        let error_type = if error_type_name.ends_with("Error") || error_type_name == "Error" {
            ErrorType::JavaScriptError
        } else {
            return None;
        };

        Some(ParsedError {
            error_type,
            message,
            error_code: None,
            locations,
            stack_frames,
            functions,
            context: Vec::new(),
            raw_input: input.to_string(),
        })
    }

    fn try_parse_java_exception(&self, input: &str) -> Option<ParsedError> {
        let first_line = input.lines().next()?;
        let caps = self.java_exception_pattern.captures(first_line)?;

        let exception_type = caps
            .get(1)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();
        let message = caps
            .get(2)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();

        let mut stack_frames = Vec::new();
        let mut locations = Vec::new();
        let mut functions = Vec::new();

        for line in input.lines().skip(1) {
            if let Some(caps) = self.java_frame_pattern.captures(line) {
                let function = caps.get(1).map(|m| m.as_str().to_string());
                let file_path = caps
                    .get(2)
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_default();
                let line_num = caps.get(3).and_then(|m| m.as_str().parse().ok());

                let location = FileLocation {
                    file_path,
                    line: line_num,
                    column: None,
                };

                locations.push(location.clone());

                if let Some(ref func) = function {
                    functions.push(func.clone());
                }

                stack_frames.push(StackFrame {
                    function,
                    location: Some(location),
                    raw_line: line.to_string(),
                });
            }
        }

        Some(ParsedError {
            error_type: ErrorType::JavaException,
            message: format!("{}: {}", exception_type, message),
            error_code: None,
            locations,
            stack_frames,
            functions,
            context: Vec::new(),
            raw_input: input.to_string(),
        })
    }

    fn try_parse_typescript_compiler(&self, input: &str) -> Option<ParsedError> {
        let caps = self.tsc_error_pattern.captures(input)?;

        let file_path = caps
            .get(1)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();
        let line = caps.get(2).and_then(|m| m.as_str().parse().ok());
        let column = caps.get(3).and_then(|m| m.as_str().parse().ok());
        let error_code = caps.get(5).map(|m| m.as_str().to_string());
        let message = caps
            .get(6)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();

        let locations = vec![FileLocation {
            file_path,
            line,
            column,
        }];

        Some(ParsedError {
            error_type: ErrorType::TypeScriptCompiler,
            message,
            error_code,
            locations,
            stack_frames: Vec::new(),
            functions: Vec::new(),
            context: Vec::new(),
            raw_input: input.to_string(),
        })
    }

    fn try_parse_c_compiler(&self, input: &str) -> Option<ParsedError> {
        let caps = self.c_compiler_pattern.captures(input)?;

        let file_path = caps
            .get(1)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();
        let line = caps.get(2).and_then(|m| m.as_str().parse().ok());
        let column = caps.get(3).and_then(|m| m.as_str().parse().ok());
        let message = caps
            .get(5)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();

        let locations = vec![FileLocation {
            file_path,
            line,
            column,
        }];

        Some(ParsedError {
            error_type: ErrorType::CCompiler,
            message,
            error_code: None,
            locations,
            stack_frames: Vec::new(),
            functions: Vec::new(),
            context: Vec::new(),
            raw_input: input.to_string(),
        })
    }

    fn try_parse_go_error(&self, input: &str) -> Option<ParsedError> {
        // Check for Go panic
        let caps = self.go_panic_pattern.captures(input)?;
        let message = caps
            .get(1)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();

        let mut stack_frames = Vec::new();
        let mut locations = Vec::new();

        for line in input.lines() {
            if let Some(caps) = self.go_frame_pattern.captures(line) {
                let file_path = caps
                    .get(1)
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_default();
                let line_num = caps.get(2).and_then(|m| m.as_str().parse().ok());

                let location = FileLocation {
                    file_path,
                    line: line_num,
                    column: None,
                };

                locations.push(location.clone());

                stack_frames.push(StackFrame {
                    function: None,
                    location: Some(location),
                    raw_line: line.to_string(),
                });
            }
        }

        Some(ParsedError {
            error_type: ErrorType::GoError,
            message,
            error_code: None,
            locations,
            stack_frames,
            functions: Vec::new(),
            context: Vec::new(),
            raw_input: input.to_string(),
        })
    }

    fn try_parse_log_line(&self, input: &str) -> Option<ParsedError> {
        if !self.log_line_pattern.is_match(input) {
            return None;
        }

        let mut locations = Vec::new();

        // Extract any file locations from the log
        for caps in self.generic_file_location_pattern.captures_iter(input) {
            locations.push(FileLocation {
                file_path: caps
                    .get(1)
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_default(),
                line: caps.get(2).and_then(|m| m.as_str().parse().ok()),
                column: caps.get(3).and_then(|m| m.as_str().parse().ok()),
            });
        }

        Some(ParsedError {
            error_type: ErrorType::LogLine,
            message: input.to_string(),
            error_code: None,
            locations,
            stack_frames: Vec::new(),
            functions: Vec::new(),
            context: Vec::new(),
            raw_input: input.to_string(),
        })
    }

    fn parse_natural_language(&self, input: &str) -> ParsedError {
        let mut locations = Vec::new();

        // Try to extract any file locations even from natural language
        for caps in self.generic_file_location_pattern.captures_iter(input) {
            locations.push(FileLocation {
                file_path: caps
                    .get(1)
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_default(),
                line: caps.get(2).and_then(|m| m.as_str().parse().ok()),
                column: caps.get(3).and_then(|m| m.as_str().parse().ok()),
            });
        }

        ParsedError {
            error_type: ErrorType::NaturalLanguage,
            message: input.to_string(),
            error_code: None,
            locations,
            stack_frames: Vec::new(),
            functions: Vec::new(),
            context: Vec::new(),
            raw_input: input.to_string(),
        }
    }
}

impl Default for ErrorParser {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_rust_compiler_error() {
        let parser = ErrorParser::new();
        let input = r#"error[E0382]: borrow of moved value: `x`
  --> src/main.rs:10:5
   |
8  |     let y = x;
   |             - value moved here
9  |
10 |     println!("{}", x);
   |                    ^ value borrowed here after move"#;

        let parsed = parser.parse(input);
        assert_eq!(parsed.error_type, ErrorType::RustCompiler);
        assert_eq!(parsed.error_code, Some("E0382".to_string()));
        assert!(parsed.message.contains("borrow of moved value"));
        assert_eq!(parsed.locations.len(), 1);
        assert_eq!(parsed.locations[0].file_path, "src/main.rs");
        assert_eq!(parsed.locations[0].line, Some(10));
    }

    #[test]
    fn test_parse_python_traceback() {
        let parser = ErrorParser::new();
        let input = r#"Traceback (most recent call last):
  File "app.py", line 42, in main
    result = process_data(data)
  File "processor.py", line 15, in process_data
    return int(value)
ValueError: invalid literal for int() with base 10: 'abc'"#;

        let parsed = parser.parse(input);
        assert_eq!(parsed.error_type, ErrorType::PythonTraceback);
        assert!(parsed.message.contains("ValueError"));
        assert_eq!(parsed.stack_frames.len(), 2);
        assert_eq!(parsed.locations[0].file_path, "app.py");
        assert_eq!(parsed.locations[0].line, Some(42));
    }

    #[test]
    fn test_parse_javascript_error() {
        let parser = ErrorParser::new();
        let input = r#"TypeError: Cannot read property 'name' of undefined
    at processUser (/app/src/user.js:25:10)
    at main (/app/src/index.js:10:5)"#;

        let parsed = parser.parse(input);
        assert_eq!(parsed.error_type, ErrorType::JavaScriptError);
        assert!(parsed.message.contains("Cannot read property"));
        assert_eq!(parsed.stack_frames.len(), 2);
    }

    #[test]
    fn test_parse_natural_language() {
        let parser = ErrorParser::new();
        let input = "Users are getting 401 errors after login when trying to access the dashboard";

        let parsed = parser.parse(input);
        assert_eq!(parsed.error_type, ErrorType::NaturalLanguage);
        assert_eq!(parsed.message, input);
    }
}
