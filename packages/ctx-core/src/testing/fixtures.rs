//! Test fixtures and sample data generators
//!
//! This module provides utilities for creating test fixtures, sample codebases,
//! and mock data for testing search and indexing functionality.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// A test fixture representing a sample codebase or data set
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestFixture {
    /// Unique name for this fixture
    pub name: String,

    /// Description of what this fixture contains
    pub description: String,

    /// Files in this fixture
    pub files: Vec<FixtureFile>,

    /// Expected collection name when indexed
    pub collection: Option<String>,

    /// Metadata about the fixture
    pub metadata: HashMap<String, serde_json::Value>,
}

/// A file within a test fixture
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FixtureFile {
    /// Relative path within the fixture
    pub path: String,

    /// File content
    pub content: String,

    /// File type/language
    pub language: Option<String>,

    /// Expected symbols in this file
    pub expected_symbols: Option<Vec<ExpectedSymbol>>,
}

/// An expected symbol in a fixture file
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpectedSymbol {
    pub name: String,
    pub kind: String,
    pub line: Option<usize>,
}

impl TestFixture {
    /// Create a new empty fixture
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: String::new(),
            files: Vec::new(),
            collection: None,
            metadata: HashMap::new(),
        }
    }

    /// Add a file to the fixture
    pub fn add_file(&mut self, path: impl Into<String>, content: impl Into<String>) -> &mut Self {
        self.files.push(FixtureFile {
            path: path.into(),
            content: content.into(),
            language: None,
            expected_symbols: None,
        });
        self
    }

    /// Write the fixture to a temporary directory
    pub fn write_to_temp(&self) -> Result<tempfile::TempDir> {
        let temp_dir = tempfile::tempdir()?;
        self.write_to(temp_dir.path())?;
        Ok(temp_dir)
    }

    /// Write the fixture to a specific directory
    pub fn write_to(&self, base_path: &Path) -> Result<()> {
        for file in &self.files {
            let file_path = base_path.join(&file.path);

            // Create parent directories
            if let Some(parent) = file_path.parent() {
                std::fs::create_dir_all(parent)?;
            }

            std::fs::write(&file_path, &file.content)?;
        }
        Ok(())
    }

    /// Load a fixture from a YAML file
    pub fn from_yaml(path: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(path)?;
        let fixture: Self = serde_yaml::from_str(&content)?;
        Ok(fixture)
    }
}

/// Builder for creating test fixtures programmatically
pub struct TestFixtureBuilder {
    fixture: TestFixture,
}

impl TestFixtureBuilder {
    /// Create a new fixture builder
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            fixture: TestFixture::new(name),
        }
    }

    /// Set the fixture description
    pub fn description(mut self, desc: impl Into<String>) -> Self {
        self.fixture.description = desc.into();
        self
    }

    /// Set the expected collection name
    pub fn collection(mut self, name: impl Into<String>) -> Self {
        self.fixture.collection = Some(name.into());
        self
    }

    /// Add a Rust file
    pub fn rust_file(mut self, path: impl Into<String>, content: impl Into<String>) -> Self {
        self.fixture.files.push(FixtureFile {
            path: path.into(),
            content: content.into(),
            language: Some("rust".to_string()),
            expected_symbols: None,
        });
        self
    }

    /// Add a TypeScript file
    pub fn typescript_file(mut self, path: impl Into<String>, content: impl Into<String>) -> Self {
        self.fixture.files.push(FixtureFile {
            path: path.into(),
            content: content.into(),
            language: Some("typescript".to_string()),
            expected_symbols: None,
        });
        self
    }

    /// Add a Python file
    pub fn python_file(mut self, path: impl Into<String>, content: impl Into<String>) -> Self {
        self.fixture.files.push(FixtureFile {
            path: path.into(),
            content: content.into(),
            language: Some("python".to_string()),
            expected_symbols: None,
        });
        self
    }

    /// Add a generic file
    pub fn file(mut self, path: impl Into<String>, content: impl Into<String>) -> Self {
        self.fixture.add_file(path, content);
        self
    }

    /// Add metadata
    pub fn metadata(mut self, key: impl Into<String>, value: serde_json::Value) -> Self {
        self.fixture.metadata.insert(key.into(), value);
        self
    }

    /// Build the fixture
    pub fn build(self) -> TestFixture {
        self.fixture
    }
}

/// Pre-built fixtures for common testing scenarios
pub mod prebuilt {
    use super::*;

    /// A minimal Rust project fixture
    pub fn minimal_rust_project() -> TestFixture {
        TestFixtureBuilder::new("minimal_rust")
            .description("Minimal Rust project with main.rs and lib.rs")
            .rust_file(
                "src/main.rs",
                r#"
mod lib;

fn main() {
    println!("{}", lib::greet("World"));
}
"#,
            )
            .rust_file(
                "src/lib.rs",
                r#"
/// Greets a person
pub fn greet(name: &str) -> String {
    format!("Hello, {}!", name)
}

/// Adds two numbers
pub fn add(a: i32, b: i32) -> i32 {
    a + b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_greet() {
        assert_eq!(greet("Test"), "Hello, Test!");
    }

    #[test]
    fn test_add() {
        assert_eq!(add(2, 3), 5);
    }
}
"#,
            )
            .file(
                "Cargo.toml",
                r#"
[package]
name = "minimal-rust"
version = "0.1.0"
edition = "2021"
"#,
            )
            .build()
    }

    /// A TypeScript/React project fixture
    pub fn typescript_react_project() -> TestFixture {
        TestFixtureBuilder::new("typescript_react")
            .description("TypeScript React project with components")
            .typescript_file(
                "src/App.tsx",
                r#"
import React from 'react';
import { Button } from './components/Button';
import { useAuth } from './hooks/useAuth';

export function App() {
    const { user, login, logout } = useAuth();

    return (
        <div className="app">
            <h1>Welcome to the App</h1>
            {user ? (
                <Button onClick={logout}>Logout</Button>
            ) : (
                <Button onClick={login}>Login</Button>
            )}
        </div>
    );
}
"#,
            )
            .typescript_file(
                "src/components/Button.tsx",
                r#"
import React from 'react';

interface ButtonProps {
    onClick: () => void;
    children: React.ReactNode;
    disabled?: boolean;
}

export function Button({ onClick, children, disabled }: ButtonProps) {
    return (
        <button onClick={onClick} disabled={disabled}>
            {children}
        </button>
    );
}
"#,
            )
            .typescript_file(
                "src/hooks/useAuth.ts",
                r#"
import { useState, useCallback } from 'react';

interface User {
    id: string;
    name: string;
    email: string;
}

export function useAuth() {
    const [user, setUser] = useState<User | null>(null);

    const login = useCallback(async () => {
        // Simulate API call
        const mockUser: User = {
            id: '1',
            name: 'Test User',
            email: 'test@example.com',
        };
        setUser(mockUser);
    }, []);

    const logout = useCallback(() => {
        setUser(null);
    }, []);

    return { user, login, logout };
}
"#,
            )
            .file(
                "package.json",
                r#"
{
    "name": "typescript-react",
    "version": "1.0.0",
    "dependencies": {
        "react": "^18.0.0",
        "react-dom": "^18.0.0"
    }
}
"#,
            )
            .build()
    }

    /// A Python project fixture
    pub fn python_project() -> TestFixture {
        TestFixtureBuilder::new("python_project")
            .description("Python project with multiple modules")
            .python_file(
                "main.py",
                r#"
from auth.login import authenticate
from utils.helpers import format_message

def main():
    """Main entry point for the application."""
    if authenticate("user", "password"):
        print(format_message("Welcome!"))
    else:
        print("Authentication failed")

if __name__ == "__main__":
    main()
"#,
            )
            .python_file(
                "auth/login.py",
                r#"
from typing import Optional
from dataclasses import dataclass

@dataclass
class User:
    """Represents a user in the system."""
    id: str
    username: str
    email: str

def authenticate(username: str, password: str) -> Optional[User]:
    """Authenticate a user with username and password.

    Args:
        username: The user's username
        password: The user's password

    Returns:
        User object if authentication successful, None otherwise
    """
    # Mock authentication
    if username == "user" and password == "password":
        return User(id="1", username=username, email=f"{username}@example.com")
    return None

def logout(user: User) -> bool:
    """Log out a user from the system."""
    return True
"#,
            )
            .python_file(
                "utils/helpers.py",
                r#"
import re
from typing import List

def format_message(message: str) -> str:
    """Format a message for display."""
    return f">>> {message} <<<"

def parse_tokens(text: str) -> List[str]:
    """Parse text into tokens."""
    return re.findall(r'\w+', text.lower())

def calculate_score(values: List[float]) -> float:
    """Calculate average score from a list of values."""
    if not values:
        return 0.0
    return sum(values) / len(values)
"#,
            )
            .file("auth/__init__.py", "")
            .file("utils/__init__.py", "")
            .build()
    }

    /// Mixed content fixture with code and documentation
    pub fn mixed_content_project() -> TestFixture {
        TestFixtureBuilder::new("mixed_content")
            .description("Project with code, documentation, and config files")
            .rust_file(
                "src/lib.rs",
                r#"
//! Main library documentation
//!
//! This library provides search functionality.

pub mod search;
pub mod index;

/// Re-export main types
pub use search::{SearchEngine, SearchResult};
pub use index::{Indexer, IndexConfig};
"#,
            )
            .rust_file(
                "src/search.rs",
                r#"
/// Search engine implementation
pub struct SearchEngine {
    config: SearchConfig,
}

/// Search result
pub struct SearchResult {
    pub score: f64,
    pub content: String,
}

impl SearchEngine {
    /// Create a new search engine
    pub fn new(config: SearchConfig) -> Self {
        Self { config }
    }

    /// Search for documents
    pub fn search(&self, query: &str) -> Vec<SearchResult> {
        vec![]
    }
}

/// Search configuration
pub struct SearchConfig {
    pub max_results: usize,
}
"#,
            )
            .file(
                "docs/README.md",
                r#"
# Project Documentation

## Overview

This project provides a search engine implementation.

## Getting Started

1. Install dependencies
2. Configure the search engine
3. Run indexing
4. Start searching

## API Reference

See the API documentation for details.
"#,
            )
            .file(
                "docs/api.md",
                r#"
# API Documentation

## SearchEngine

The main search engine class.

### Methods

- `new(config)` - Create a new search engine
- `search(query)` - Search for documents

## SearchResult

Represents a search result.

### Fields

- `score` - Relevance score (0.0-1.0)
- `content` - The matched content
"#,
            )
            .file(
                "config.toml",
                r#"
[search]
max_results = 10
timeout_ms = 5000

[index]
chunk_size = 1000
overlap = 100
"#,
            )
            .build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fixture_builder() {
        let fixture = TestFixtureBuilder::new("test")
            .description("Test fixture")
            .file("test.txt", "content")
            .build();

        assert_eq!(fixture.name, "test");
        assert_eq!(fixture.files.len(), 1);
    }

    #[test]
    fn test_write_fixture() {
        let fixture = TestFixtureBuilder::new("test")
            .file("src/main.rs", "fn main() {}")
            .file("src/lib.rs", "pub fn foo() {}")
            .build();

        let temp = fixture.write_to_temp().unwrap();

        assert!(temp.path().join("src/main.rs").exists());
        assert!(temp.path().join("src/lib.rs").exists());
    }

    #[test]
    fn test_prebuilt_fixtures() {
        let rust = prebuilt::minimal_rust_project();
        assert!(!rust.files.is_empty());

        let ts = prebuilt::typescript_react_project();
        assert!(!ts.files.is_empty());

        let py = prebuilt::python_project();
        assert!(!py.files.is_empty());
    }
}
