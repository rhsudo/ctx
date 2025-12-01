//! Language detection module for mapping file extensions to Swiftide's SupportedLanguages.
//!
//! This module provides utilities for detecting programming languages from file paths
//! and mapping them to tree-sitter language parsers via Swiftide's SupportedLanguages enum.

use std::path::Path;
use swiftide::integrations::treesitter::SupportedLanguages;

/// Maps a file extension to a SupportedLanguages enum if supported.
///
/// Returns `None` for unsupported languages, which should fall back to text-based chunking.
pub fn detect_language(path: &Path) -> Option<SupportedLanguages> {
    let ext = path.extension()?.to_str()?.to_lowercase();

    match ext.as_str() {
        // Rust
        "rs" => Some(SupportedLanguages::Rust),

        // Python
        "py" | "pyi" => Some(SupportedLanguages::Python),

        // JavaScript/TypeScript
        "js" | "jsx" => Some(SupportedLanguages::Javascript),
        "ts" | "tsx" => Some(SupportedLanguages::Typescript),

        // Java
        "java" => Some(SupportedLanguages::Java),

        // Go
        "go" => Some(SupportedLanguages::Go),

        // Ruby
        "rb" => Some(SupportedLanguages::Ruby),

        // C/C++
        "c" | "h" => Some(SupportedLanguages::C),
        "cc" | "cpp" | "cxx" | "hpp" | "hxx" => Some(SupportedLanguages::Cpp),

        // Elixir
        "ex" | "exs" => Some(SupportedLanguages::Elixir),

        // Solidity
        "sol" => Some(SupportedLanguages::Solidity),

        // HTML
        "html" | "htm" | "xhtml" => Some(SupportedLanguages::HTML),

        // Unsupported - will fall back to ChunkText
        _ => None,
    }
}

/// Checks if a file extension is supported for AST-based code chunking.
pub fn is_language_supported(path: &Path) -> bool {
    detect_language(path).is_some()
}

/// Returns the language name as a string for logging/display purposes.
pub fn language_name(path: &Path) -> &'static str {
    match detect_language(path) {
        Some(SupportedLanguages::Rust) => "Rust",
        Some(SupportedLanguages::Python) => "Python",
        Some(SupportedLanguages::Javascript) => "JavaScript",
        Some(SupportedLanguages::Typescript) => "TypeScript",
        Some(SupportedLanguages::Java) => "Java",
        Some(SupportedLanguages::Go) => "Go",
        Some(SupportedLanguages::Ruby) => "Ruby",
        Some(SupportedLanguages::C) => "C",
        Some(SupportedLanguages::Cpp) => "C++",
        Some(SupportedLanguages::Elixir) => "Elixir",
        Some(SupportedLanguages::Solidity) => "Solidity",
        Some(SupportedLanguages::HTML) => "HTML",
        None => "Unknown",
        // Handle any future additions to SupportedLanguages
        #[allow(unreachable_patterns)]
        _ => "Unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_rust() {
        assert_eq!(
            detect_language(Path::new("main.rs")),
            Some(SupportedLanguages::Rust)
        );
    }

    #[test]
    fn test_detect_python() {
        assert_eq!(
            detect_language(Path::new("script.py")),
            Some(SupportedLanguages::Python)
        );
        assert_eq!(
            detect_language(Path::new("types.pyi")),
            Some(SupportedLanguages::Python)
        );
    }

    #[test]
    fn test_detect_javascript() {
        assert_eq!(
            detect_language(Path::new("app.js")),
            Some(SupportedLanguages::Javascript)
        );
        assert_eq!(
            detect_language(Path::new("Component.jsx")),
            Some(SupportedLanguages::Javascript)
        );
    }

    #[test]
    fn test_detect_typescript() {
        assert_eq!(
            detect_language(Path::new("app.ts")),
            Some(SupportedLanguages::Typescript)
        );
        assert_eq!(
            detect_language(Path::new("Component.tsx")),
            Some(SupportedLanguages::Typescript)
        );
    }

    #[test]
    fn test_detect_java() {
        assert_eq!(
            detect_language(Path::new("Main.java")),
            Some(SupportedLanguages::Java)
        );
    }

    #[test]
    fn test_detect_go() {
        assert_eq!(
            detect_language(Path::new("main.go")),
            Some(SupportedLanguages::Go)
        );
    }

    #[test]
    fn test_detect_ruby() {
        assert_eq!(
            detect_language(Path::new("script.rb")),
            Some(SupportedLanguages::Ruby)
        );
    }

    #[test]
    fn test_detect_c() {
        assert_eq!(
            detect_language(Path::new("main.c")),
            Some(SupportedLanguages::C)
        );
        assert_eq!(
            detect_language(Path::new("header.h")),
            Some(SupportedLanguages::C)
        );
    }

    #[test]
    fn test_detect_cpp() {
        assert_eq!(
            detect_language(Path::new("main.cpp")),
            Some(SupportedLanguages::Cpp)
        );
        assert_eq!(
            detect_language(Path::new("main.cc")),
            Some(SupportedLanguages::Cpp)
        );
        assert_eq!(
            detect_language(Path::new("header.hpp")),
            Some(SupportedLanguages::Cpp)
        );
    }

    #[test]
    fn test_detect_unsupported() {
        assert_eq!(detect_language(Path::new("document.md")), None);
        assert_eq!(detect_language(Path::new("config.yaml")), None);
        assert_eq!(detect_language(Path::new("data.json")), None);
        assert_eq!(detect_language(Path::new("notes.txt")), None);
    }

    #[test]
    fn test_is_supported() {
        assert!(is_language_supported(Path::new("main.rs")));
        assert!(is_language_supported(Path::new("app.py")));
        assert!(!is_language_supported(Path::new("readme.md")));
    }

    #[test]
    fn test_case_insensitive() {
        assert_eq!(
            detect_language(Path::new("main.RS")),
            Some(SupportedLanguages::Rust)
        );
        assert_eq!(
            detect_language(Path::new("script.PY")),
            Some(SupportedLanguages::Python)
        );
    }
}

