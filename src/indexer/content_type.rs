//! Content type classification for indexed chunks
//!
//! Classifies chunks by content type (code, docs, test, config, generated, data)
//! to enable filtering during search. Classification is based on file paths
//! and extensions using configurable rules.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Content types for indexed chunks
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ContentType {
    /// Source code files (not tests)
    #[default]
    Code,
    /// Test files
    Test,
    /// Documentation (markdown, rst, txt)
    Docs,
    /// Configuration files (toml, yaml, json, etc.)
    Config,
    /// Generated/vendor files
    Generated,
    /// Data files (csv, sql schemas)
    Data,
}

impl ContentType {
    /// Parse content type from string
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "code" => Some(Self::Code),
            "test" => Some(Self::Test),
            "docs" | "doc" | "documentation" => Some(Self::Docs),
            "config" | "configuration" => Some(Self::Config),
            "generated" | "gen" | "vendor" => Some(Self::Generated),
            "data" => Some(Self::Data),
            _ => None,
        }
    }

    /// Get string representation
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Test => "test",
            Self::Docs => "docs",
            Self::Config => "config",
            Self::Generated => "generated",
            Self::Data => "data",
        }
    }
}

impl std::fmt::Display for ContentType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// Classifier for determining content type from file paths
#[derive(Debug, Clone)]
pub struct ContentTypeClassifier {
    /// Patterns for test files
    test_patterns: Vec<String>,
    /// Patterns for documentation files
    docs_patterns: Vec<String>,
    /// Patterns for generated/vendor files
    generated_patterns: Vec<String>,
    /// Extensions for config files
    config_extensions: Vec<String>,
    /// Extensions for documentation files
    docs_extensions: Vec<String>,
    /// Extensions for data files
    data_extensions: Vec<String>,
    /// Extensions for code files
    code_extensions: Vec<String>,
}

impl Default for ContentTypeClassifier {
    fn default() -> Self {
        Self::new()
    }
}

impl ContentTypeClassifier {
    /// Create a new classifier with default patterns
    pub fn new() -> Self {
        Self {
            test_patterns: vec![
                "_test.".to_string(),
                "_spec.".to_string(),
                ".test.".to_string(),
                ".spec.".to_string(),
                "/tests/".to_string(),
                "/test/".to_string(),
                "/spec/".to_string(),
                "/__tests__/".to_string(),
                "/testing/".to_string(),
            ],
            docs_patterns: vec![
                "/docs/".to_string(),
                "/doc/".to_string(),
                "/documentation/".to_string(),
                "README".to_string(),
                "CONTRIBUTING".to_string(),
                "CHANGELOG".to_string(),
                "LICENSE".to_string(),
                "AUTHORS".to_string(),
                "HISTORY".to_string(),
            ],
            generated_patterns: vec![
                "/vendor/".to_string(),
                "vendor/".to_string(), // Also match at start of path
                "/node_modules/".to_string(),
                "node_modules/".to_string(),
                "/dist/".to_string(),
                "dist/".to_string(),
                "/build/".to_string(),
                "/target/".to_string(),
                "target/".to_string(),
                "/__pycache__/".to_string(),
                "/.venv/".to_string(),
                "/venv/".to_string(),
                ".generated.".to_string(),
                ".g.".to_string(),
                ".pb.".to_string(),
                "_pb2.py".to_string(),
                ".min.js".to_string(),
                ".min.css".to_string(),
                ".bundle.".to_string(),
                "/generated/".to_string(),
                "/gen/".to_string(),
                ".lock".to_string(),
            ],
            config_extensions: vec![
                "toml".to_string(),
                "yaml".to_string(),
                "yml".to_string(),
                "json".to_string(),
                "xml".to_string(),
                "ini".to_string(),
                "cfg".to_string(),
                "conf".to_string(),
                "config".to_string(),
                "env".to_string(),
                "properties".to_string(),
            ],
            docs_extensions: vec![
                "md".to_string(),
                "mdx".to_string(),
                "txt".to_string(),
                "rst".to_string(),
                "adoc".to_string(),
                "asciidoc".to_string(),
            ],
            data_extensions: vec![
                "csv".to_string(),
                "sql".to_string(),
                "graphql".to_string(),
                "gql".to_string(),
            ],
            code_extensions: vec![
                "rs".to_string(),
                "py".to_string(),
                "ts".to_string(),
                "tsx".to_string(),
                "js".to_string(),
                "jsx".to_string(),
                "go".to_string(),
                "java".to_string(),
                "c".to_string(),
                "cpp".to_string(),
                "cc".to_string(),
                "cxx".to_string(),
                "h".to_string(),
                "hpp".to_string(),
                "hxx".to_string(),
                "rb".to_string(),
                "php".to_string(),
                "swift".to_string(),
                "kt".to_string(),
                "kts".to_string(),
                "scala".to_string(),
                "cs".to_string(),
                "fs".to_string(),
                "vb".to_string(),
                "lua".to_string(),
                "pl".to_string(),
                "pm".to_string(),
                "r".to_string(),
                "jl".to_string(),
                "ex".to_string(),
                "exs".to_string(),
                "erl".to_string(),
                "hrl".to_string(),
                "hs".to_string(),
                "ml".to_string(),
                "mli".to_string(),
                "clj".to_string(),
                "cljs".to_string(),
                "elm".to_string(),
                "vue".to_string(),
                "svelte".to_string(),
                "dart".to_string(),
                "nim".to_string(),
                "zig".to_string(),
                "v".to_string(),
                "cr".to_string(),
            ],
        }
    }

    /// Classify a file path into a content type
    pub fn classify(&self, path: &Path) -> ContentType {
        let path_str = path.to_string_lossy().to_lowercase();
        let path_str = path_str.replace('\\', "/"); // Normalize path separators

        // Check for generated/vendor files first (highest priority)
        for pattern in &self.generated_patterns {
            if path_str.contains(pattern) {
                return ContentType::Generated;
            }
        }

        // Get extension
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
            .unwrap_or_default();

        // Check for test files (before code, as tests are also code)
        // Only check test patterns for code-like extensions
        if self.code_extensions.contains(&extension) {
            for pattern in &self.test_patterns {
                if path_str.contains(pattern) {
                    return ContentType::Test;
                }
            }
        }

        // Check for documentation files by path pattern
        for pattern in &self.docs_patterns {
            if path_str.contains(&pattern.to_lowercase()) {
                // If it's a code file in docs folder, still classify as docs
                if self.docs_extensions.contains(&extension) {
                    return ContentType::Docs;
                }
                // Code files in docs folders (examples) are still code
                if self.code_extensions.contains(&extension) {
                    return ContentType::Code;
                }
            }
        }

        // Check by extension
        if self.docs_extensions.contains(&extension) {
            return ContentType::Docs;
        }

        if self.data_extensions.contains(&extension) {
            return ContentType::Data;
        }

        // Config files - check extension and special filenames
        if self.config_extensions.contains(&extension) {
            return ContentType::Config;
        }

        // Check for special config files without extensions or unusual extensions
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_lowercase();

        let config_files = [
            "dockerfile",
            "makefile",
            "gemfile",
            "rakefile",
            "procfile",
            "vagrantfile",
            "brewfile",
            ".gitignore",
            ".dockerignore",
            ".editorconfig",
            ".eslintrc",
            ".prettierrc",
            ".babelrc",
            "tsconfig.json",
            "package.json",
            "cargo.toml",
            "go.mod",
            "go.sum",
            "requirements.txt",
            "setup.py",
            "setup.cfg",
            "pyproject.toml",
            "composer.json",
            "build.gradle",
            "pom.xml",
            "cmakelists.txt",
        ];

        for config_file in config_files {
            if filename == config_file || filename.ends_with(config_file) {
                return ContentType::Config;
            }
        }

        // Code files
        if self.code_extensions.contains(&extension) {
            return ContentType::Code;
        }

        // Default to code for unknown extensions (conservative)
        ContentType::Code
    }

    /// Classify from a path string
    pub fn classify_str(&self, path: &str) -> ContentType {
        self.classify(Path::new(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_classify_code_files() {
        let classifier = ContentTypeClassifier::new();

        assert_eq!(classifier.classify_str("src/main.rs"), ContentType::Code);
        assert_eq!(classifier.classify_str("lib/auth.py"), ContentType::Code);
        assert_eq!(classifier.classify_str("app/handler.ts"), ContentType::Code);
        assert_eq!(classifier.classify_str("pkg/server.go"), ContentType::Code);
        assert_eq!(
            classifier.classify_str("src/Service.java"),
            ContentType::Code
        );
    }

    #[test]
    fn test_classify_test_files() {
        let classifier = ContentTypeClassifier::new();

        assert_eq!(
            classifier.classify_str("src/auth_test.rs"),
            ContentType::Test
        );
        assert_eq!(
            classifier.classify_str("tests/integration_test.rs"),
            ContentType::Test
        );
        assert_eq!(
            classifier.classify_str("test/auth_spec.py"),
            ContentType::Test
        );
        assert_eq!(
            classifier.classify_str("src/__tests__/auth.test.ts"),
            ContentType::Test
        );
        assert_eq!(
            classifier.classify_str("spec/models/user_spec.rb"),
            ContentType::Test
        );
    }

    #[test]
    fn test_classify_docs_files() {
        let classifier = ContentTypeClassifier::new();

        assert_eq!(classifier.classify_str("README.md"), ContentType::Docs);
        assert_eq!(classifier.classify_str("docs/guide.md"), ContentType::Docs);
        assert_eq!(
            classifier.classify_str("CONTRIBUTING.md"),
            ContentType::Docs
        );
        assert_eq!(classifier.classify_str("doc/api.rst"), ContentType::Docs);
        assert_eq!(
            classifier.classify_str("documentation/setup.txt"),
            ContentType::Docs
        );
    }

    #[test]
    fn test_classify_config_files() {
        let classifier = ContentTypeClassifier::new();

        assert_eq!(classifier.classify_str("config.toml"), ContentType::Config);
        assert_eq!(
            classifier.classify_str("settings.yaml"),
            ContentType::Config
        );
        assert_eq!(
            classifier.classify_str("config/database.yml"),
            ContentType::Config
        );
        assert_eq!(classifier.classify_str("package.json"), ContentType::Config);
        assert_eq!(classifier.classify_str("Dockerfile"), ContentType::Config);
        assert_eq!(classifier.classify_str("Makefile"), ContentType::Config);
        assert_eq!(classifier.classify_str(".gitignore"), ContentType::Config);
        assert_eq!(classifier.classify_str("Cargo.toml"), ContentType::Config);
    }

    #[test]
    fn test_classify_generated_files() {
        let classifier = ContentTypeClassifier::new();

        assert_eq!(
            classifier.classify_str("vendor/lib/auth.go"),
            ContentType::Generated
        );
        assert_eq!(
            classifier.classify_str("node_modules/lodash/index.js"),
            ContentType::Generated
        );
        assert_eq!(
            classifier.classify_str("dist/bundle.js"),
            ContentType::Generated
        );
        assert_eq!(
            classifier.classify_str("target/debug/main"),
            ContentType::Generated
        );
        assert_eq!(
            classifier.classify_str("src/proto.generated.ts"),
            ContentType::Generated
        );
        assert_eq!(
            classifier.classify_str("api_pb2.py"),
            ContentType::Generated
        );
        assert_eq!(
            classifier.classify_str("app.min.js"),
            ContentType::Generated
        );
    }

    #[test]
    fn test_classify_data_files() {
        let classifier = ContentTypeClassifier::new();

        assert_eq!(classifier.classify_str("data/users.csv"), ContentType::Data);
        assert_eq!(
            classifier.classify_str("migrations/001_init.sql"),
            ContentType::Data
        );
        assert_eq!(classifier.classify_str("schema.graphql"), ContentType::Data);
    }

    #[test]
    fn test_code_in_docs_folder() {
        let classifier = ContentTypeClassifier::new();

        // Code examples in docs folder should still be code
        assert_eq!(
            classifier.classify_str("docs/examples/auth.rs"),
            ContentType::Code
        );
        assert_eq!(
            classifier.classify_str("documentation/samples/api.py"),
            ContentType::Code
        );
    }

    #[test]
    fn test_content_type_parse() {
        assert_eq!(ContentType::parse("code"), Some(ContentType::Code));
        assert_eq!(ContentType::parse("CODE"), Some(ContentType::Code));
        assert_eq!(ContentType::parse("test"), Some(ContentType::Test));
        assert_eq!(ContentType::parse("docs"), Some(ContentType::Docs));
        assert_eq!(ContentType::parse("doc"), Some(ContentType::Docs));
        assert_eq!(ContentType::parse("config"), Some(ContentType::Config));
        assert_eq!(
            ContentType::parse("generated"),
            Some(ContentType::Generated)
        );
        assert_eq!(ContentType::parse("vendor"), Some(ContentType::Generated));
        assert_eq!(ContentType::parse("data"), Some(ContentType::Data));
        assert_eq!(ContentType::parse("unknown"), None);
    }

    #[test]
    fn test_content_type_as_str() {
        assert_eq!(ContentType::Code.as_str(), "code");
        assert_eq!(ContentType::Test.as_str(), "test");
        assert_eq!(ContentType::Docs.as_str(), "docs");
        assert_eq!(ContentType::Config.as_str(), "config");
        assert_eq!(ContentType::Generated.as_str(), "generated");
        assert_eq!(ContentType::Data.as_str(), "data");
    }
}
