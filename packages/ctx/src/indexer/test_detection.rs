//! Test file detection using Probe's test detection capabilities
//!
//! This module provides enhanced test file detection by leveraging the
//! `probe_code::language::test_detection::is_test_file` function, which
//! offers language-aware test file detection beyond simple path patterns.

use std::path::Path;

/// Check if a file is a test file using Probe's detection logic.
///
/// Probe's test detection considers:
/// - Language-specific file naming conventions (e.g., `*_test.rs`, `*.test.ts`, `test_*.py`)
/// - Common test directory patterns (`/test/`, `/tests/`, `/__tests__/`, etc.)
///
/// # Arguments
/// * `path` - The path to check (can be relative or absolute)
///
/// # Returns
/// `true` if the file is detected as a test file, `false` otherwise
pub fn is_test_file(path: &Path) -> bool {
    probe_code::language::is_test_file(path)
}

/// Check if a file path string represents a test file
pub fn is_test_file_str(path: &str) -> bool {
    is_test_file(Path::new(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rust_test_files() {
        // Rust naming conventions
        assert!(is_test_file_str("src/auth_test.rs"));
        assert!(is_test_file_str("src/auth_tests.rs"));
        assert!(is_test_file_str("test_auth.rs"));
        assert!(is_test_file_str("tests.rs"));

        // Non-test Rust files
        assert!(!is_test_file_str("src/auth.rs"));
        assert!(!is_test_file_str("src/main.rs"));
    }

    #[test]
    fn test_javascript_test_files() {
        // JavaScript/TypeScript naming conventions
        assert!(is_test_file_str("src/auth.test.js"));
        assert!(is_test_file_str("src/auth.spec.js"));
        assert!(is_test_file_str("src/auth.test.ts"));
        assert!(is_test_file_str("src/auth.spec.ts"));
        assert!(is_test_file_str("src/auth.test.tsx"));
        assert!(is_test_file_str("src/auth.spec.tsx"));

        // Non-test JS files
        assert!(!is_test_file_str("src/auth.js"));
        assert!(!is_test_file_str("src/auth.ts"));
    }

    #[test]
    fn test_python_test_files() {
        // Python naming conventions
        assert!(is_test_file_str("test_auth.py"));
        assert!(is_test_file_str("auth_test.py"));

        // Non-test Python files
        assert!(!is_test_file_str("auth.py"));
        assert!(!is_test_file_str("main.py"));
    }

    #[test]
    fn test_go_test_files() {
        // Go naming conventions
        assert!(is_test_file_str("auth_test.go"));
        assert!(is_test_file_str("main_test.go"));

        // Non-test Go files
        assert!(!is_test_file_str("auth.go"));
        assert!(!is_test_file_str("main.go"));
    }

    #[test]
    fn test_java_test_files() {
        // Java naming conventions
        assert!(is_test_file_str("AuthTest.java"));
        assert!(is_test_file_str("TestAuth.java"));

        // Non-test Java files
        assert!(!is_test_file_str("Auth.java"));
        assert!(!is_test_file_str("AuthService.java"));
    }

    #[test]
    fn test_directory_patterns() {
        // Common test directories - Probe requires paths with /dir/ format
        assert!(is_test_file_str("/test/auth.rs"));
        assert!(is_test_file_str("/tests/auth.rs"));
        assert!(is_test_file_str("/spec/auth.rb"));
        assert!(is_test_file_str("/specs/auth.rb"));
        assert!(is_test_file_str("/__tests__/auth.js"));
        assert!(is_test_file_str("/__test__/auth.js"));
        assert!(is_test_file_str("src/test/auth.rs"));
        assert!(is_test_file_str("src/tests/auth.rs"));

        // Non-test directories
        assert!(!is_test_file_str("src/auth.rs"));
        assert!(!is_test_file_str("lib/auth.py"));
    }

    #[test]
    fn test_ruby_test_files() {
        // Ruby naming conventions
        assert!(is_test_file_str("test_auth.rb"));
        assert!(is_test_file_str("auth_test.rb"));
        assert!(is_test_file_str("auth_spec.rb"));

        // Non-test Ruby files
        assert!(!is_test_file_str("auth.rb"));
    }

    #[test]
    fn test_php_test_files() {
        // PHP naming conventions
        assert!(is_test_file_str("AuthTest.php"));
        assert!(is_test_file_str("TestAuth.php"));

        // Non-test PHP files
        assert!(!is_test_file_str("Auth.php"));
    }
}
