//! E2E Test Helpers
//!
//! Reusable utilities for end-to-end testing of ctx workflows.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// Configuration for E2E tests
#[derive(Debug, Clone)]
pub struct E2ETestConfig {
    /// Qdrant endpoint
    pub qdrant_url: String,
    /// Embedding endpoint
    pub embedding_url: String,
    /// Chat endpoint (for synthesis)
    pub chat_url: Option<String>,
    /// Test timeout
    pub timeout: Duration,
    /// Whether to skip tests that require external services
    pub skip_external: bool,
}

impl Default for E2ETestConfig {
    fn default() -> Self {
        Self {
            qdrant_url: std::env::var("QDRANT_URL")
                .unwrap_or_else(|_| "http://localhost:6334".to_string()),
            embedding_url: std::env::var("EMBEDDING_URL")
                .unwrap_or_else(|_| "http://localhost:11434/api/embed".to_string()),
            chat_url: std::env::var("CHAT_URL").ok(),
            timeout: Duration::from_secs(60),
            skip_external: std::env::var("SKIP_EXTERNAL_TESTS").is_ok(),
        }
    }
}

impl E2ETestConfig {
    /// Check if external services are available
    pub fn check_services(&self) -> ServiceStatus {
        ServiceStatus {
            qdrant_available: check_http_endpoint(&self.qdrant_url),
            embedding_available: check_http_endpoint(&self.embedding_url),
            chat_available: self
                .chat_url
                .as_ref()
                .map(|u| check_http_endpoint(u))
                .unwrap_or(false),
        }
    }
}

/// Status of external services
#[derive(Debug, Clone)]
pub struct ServiceStatus {
    pub qdrant_available: bool,
    pub embedding_available: bool,
    pub chat_available: bool,
}

impl ServiceStatus {
    pub fn all_available(&self) -> bool {
        self.qdrant_available && self.embedding_available
    }

    pub fn with_chat(&self) -> bool {
        self.all_available() && self.chat_available
    }
}

fn check_http_endpoint(url: &str) -> bool {
    // Simple sync check - just try to connect
    std::net::TcpStream::connect_timeout(
        &url.replace("http://", "")
            .replace("https://", "")
            .parse()
            .unwrap_or_else(|_| "127.0.0.1:0".parse().unwrap()),
        Duration::from_secs(2),
    )
    .is_ok()
}

/// Test fixture representing a sample codebase
pub struct TestCodebase {
    pub root: TempDir,
    pub name: String,
    pub files: Vec<TestFile>,
}

/// A file in the test codebase
#[derive(Debug, Clone)]
pub struct TestFile {
    pub path: String,
    pub content: String,
    pub language: Option<String>,
}

impl TestCodebase {
    /// Create a new empty test codebase
    pub fn new(name: &str) -> Self {
        let root = TempDir::new().expect("Failed to create temp dir");
        Self {
            root,
            name: name.to_string(),
            files: Vec::new(),
        }
    }

    /// Add a file to the codebase
    pub fn add_file(&mut self, path: &str, content: &str) -> &mut Self {
        let full_path = self.root.path().join(path);
        if let Some(parent) = full_path.parent() {
            fs::create_dir_all(parent).expect("Failed to create directories");
        }
        fs::write(&full_path, content).expect("Failed to write file");

        let language = path
            .rsplit('.')
            .next()
            .map(|ext| match ext {
                "rs" => "rust",
                "py" => "python",
                "js" => "javascript",
                "ts" => "typescript",
                "md" => "markdown",
                "toml" => "toml",
                "yaml" | "yml" => "yaml",
                "json" => "json",
                _ => ext,
            })
            .map(String::from);

        self.files.push(TestFile {
            path: path.to_string(),
            content: content.to_string(),
            language,
        });

        self
    }

    /// Get the root path
    pub fn path(&self) -> &Path {
        self.root.path()
    }

    /// Create a minimal Rust project
    pub fn rust_project() -> Self {
        let mut codebase = Self::new("rust-test-project");

        codebase.add_file(
            "Cargo.toml",
            r#"[package]
name = "test-project"
version = "0.1.0"
edition = "2021"

[dependencies]
serde = { version = "1.0", features = ["derive"] }
tokio = { version = "1", features = ["full"] }
"#,
        );

        codebase.add_file(
            "src/main.rs",
            r#"//! Main entry point for the test application

mod config;
mod auth;
mod handlers;

use config::Config;
use auth::Authenticator;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::load()?;
    let auth = Authenticator::new(&config);

    println!("Starting server with config: {:?}", config);

    handlers::run_server(config, auth).await?;

    Ok(())
}
"#,
        );

        codebase.add_file(
            "src/config.rs",
            r#"//! Configuration module

use serde::{Deserialize, Serialize};

/// Application configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Server port
    pub port: u16,
    /// Database URL
    pub database_url: String,
    /// API key for external services
    #[serde(default)]
    pub api_key: Option<String>,
}

impl Config {
    /// Load configuration from environment or file
    pub fn load() -> Result<Self, ConfigError> {
        // Try environment first
        if let Ok(port) = std::env::var("PORT") {
            return Ok(Self {
                port: port.parse().unwrap_or(8080),
                database_url: std::env::var("DATABASE_URL").unwrap_or_default(),
                api_key: std::env::var("API_KEY").ok(),
            });
        }

        // Default configuration
        Ok(Self::default())
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            port: 8080,
            database_url: "postgres://localhost/test".to_string(),
            api_key: None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("Missing required configuration: {0}")]
    Missing(String),
    #[error("Invalid configuration value: {0}")]
    Invalid(String),
}
"#,
        );

        codebase.add_file(
            "src/auth.rs",
            r#"//! Authentication module

use crate::config::Config;

/// Handles user authentication
pub struct Authenticator {
    secret: String,
}

impl Authenticator {
    /// Create a new authenticator
    pub fn new(config: &Config) -> Self {
        Self {
            secret: config.api_key.clone().unwrap_or_else(|| "default-secret".to_string()),
        }
    }

    /// Authenticate a user with a token
    pub fn authenticate(&self, token: &str) -> Result<User, AuthError> {
        if token.is_empty() {
            return Err(AuthError::InvalidToken);
        }

        // Validate token (simplified)
        if token.starts_with("valid_") {
            Ok(User {
                id: 1,
                username: "authenticated_user".to_string(),
            })
        } else {
            Err(AuthError::InvalidToken)
        }
    }

    /// Generate a new token for a user
    pub fn generate_token(&self, user: &User) -> String {
        format!("valid_{}_{}", user.id, &self.secret[..8.min(self.secret.len())])
    }
}

/// Represents an authenticated user
#[derive(Debug, Clone)]
pub struct User {
    pub id: u64,
    pub username: String,
}

/// Authentication errors
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("Invalid token")]
    InvalidToken,
    #[error("Token expired")]
    TokenExpired,
    #[error("User not found")]
    UserNotFound,
}
"#,
        );

        codebase.add_file(
            "src/handlers.rs",
            r#"//! HTTP handlers

use crate::auth::Authenticator;
use crate::config::Config;

/// Run the HTTP server
pub async fn run_server(config: Config, auth: Authenticator) -> Result<(), ServerError> {
    println!("Server starting on port {}", config.port);

    // Simulate server loop
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        break; // Exit immediately for testing
    }

    Ok(())
}

/// Handle authentication request
pub async fn handle_auth(
    auth: &Authenticator,
    token: &str,
) -> Result<AuthResponse, ServerError> {
    match auth.authenticate(token) {
        Ok(user) => Ok(AuthResponse {
            success: true,
            user_id: Some(user.id),
            message: "Authenticated successfully".to_string(),
        }),
        Err(e) => Ok(AuthResponse {
            success: false,
            user_id: None,
            message: format!("Authentication failed: {}", e),
        }),
    }
}

/// Authentication response
#[derive(Debug)]
pub struct AuthResponse {
    pub success: bool,
    pub user_id: Option<u64>,
    pub message: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("Server error: {0}")]
    Internal(String),
}
"#,
        );

        codebase.add_file(
            "tests/auth_test.rs",
            r#"//! Authentication tests

use test_project::auth::{Authenticator, AuthError};
use test_project::config::Config;

#[test]
fn test_authenticate_valid_token() {
    let config = Config::default();
    let auth = Authenticator::new(&config);

    let result = auth.authenticate("valid_token_123");
    assert!(result.is_ok());

    let user = result.unwrap();
    assert_eq!(user.username, "authenticated_user");
}

#[test]
fn test_authenticate_empty_token() {
    let config = Config::default();
    let auth = Authenticator::new(&config);

    let result = auth.authenticate("");
    assert!(matches!(result, Err(AuthError::InvalidToken)));
}

#[test]
fn test_authenticate_invalid_token() {
    let config = Config::default();
    let auth = Authenticator::new(&config);

    let result = auth.authenticate("invalid_token");
    assert!(matches!(result, Err(AuthError::InvalidToken)));
}

#[test]
fn test_generate_token() {
    let config = Config::default();
    let auth = Authenticator::new(&config);

    let user = test_project::auth::User {
        id: 42,
        username: "test_user".to_string(),
    };

    let token = auth.generate_token(&user);
    assert!(token.starts_with("valid_42_"));
}
"#,
        );

        codebase.add_file(
            "README.md",
            r#"# Test Project

A sample Rust application for testing the ctx indexer.

## Features

- Configuration management
- User authentication
- HTTP handlers

## Getting Started

```bash
cargo build
cargo run
```

## Configuration

Set the following environment variables:

- `PORT`: Server port (default: 8080)
- `DATABASE_URL`: Database connection string
- `API_KEY`: API key for external services
"#,
        );

        codebase
    }

    /// Create a TypeScript/JavaScript project
    pub fn typescript_project() -> Self {
        let mut codebase = Self::new("typescript-test-project");

        codebase.add_file(
            "package.json",
            r#"{
  "name": "test-project",
  "version": "1.0.0",
  "scripts": {
    "start": "ts-node src/index.ts",
    "test": "jest"
  },
  "dependencies": {
    "express": "^4.18.0"
  },
  "devDependencies": {
    "typescript": "^5.0.0",
    "@types/node": "^20.0.0",
    "jest": "^29.0.0"
  }
}
"#,
        );

        codebase.add_file(
            "src/index.ts",
            r#"/**
 * Main entry point for the application
 */
import { createServer } from './server';
import { Config } from './config';

async function main(): Promise<void> {
  const config = Config.load();
  const server = createServer(config);

  server.listen(config.port, () => {
    console.log(`Server running on port ${config.port}`);
  });
}

main().catch(console.error);
"#,
        );

        codebase.add_file(
            "src/config.ts",
            r#"/**
 * Configuration module
 */

export interface Config {
  port: number;
  databaseUrl: string;
  apiKey?: string;
}

export class Config {
  port: number;
  databaseUrl: string;
  apiKey?: string;

  constructor(options: Partial<Config> = {}) {
    this.port = options.port ?? 3000;
    this.databaseUrl = options.databaseUrl ?? 'postgres://localhost/test';
    this.apiKey = options.apiKey;
  }

  static load(): Config {
    return new Config({
      port: parseInt(process.env.PORT ?? '3000', 10),
      databaseUrl: process.env.DATABASE_URL ?? 'postgres://localhost/test',
      apiKey: process.env.API_KEY,
    });
  }
}
"#,
        );

        codebase.add_file(
            "src/auth.ts",
            r#"/**
 * Authentication utilities
 */

export interface User {
  id: number;
  username: string;
  email: string;
}

export class AuthenticationError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'AuthenticationError';
  }
}

export class Authenticator {
  private secret: string;

  constructor(secret: string) {
    this.secret = secret;
  }

  /**
   * Authenticate a user with a token
   */
  authenticate(token: string): User {
    if (!token) {
      throw new AuthenticationError('Token is required');
    }

    if (token.startsWith('valid_')) {
      return {
        id: 1,
        username: 'authenticated_user',
        email: 'user@example.com',
      };
    }

    throw new AuthenticationError('Invalid token');
  }

  /**
   * Generate a new token for a user
   */
  generateToken(user: User): string {
    return `valid_${user.id}_${this.secret.substring(0, 8)}`;
  }
}
"#,
        );

        codebase
    }

    /// Create a Python project
    pub fn python_project() -> Self {
        let mut codebase = Self::new("python-test-project");

        codebase.add_file(
            "pyproject.toml",
            r#"[project]
name = "test-project"
version = "0.1.0"
requires-python = ">=3.9"

[project.dependencies]
fastapi = ">=0.100.0"
pydantic = ">=2.0.0"
"#,
        );

        codebase.add_file(
            "src/__init__.py",
            r#""""Test project package."""
"#,
        );

        codebase.add_file(
            "src/main.py",
            r#""""Main entry point for the application."""

from .config import Config
from .auth import Authenticator

def main() -> None:
    """Start the application."""
    config = Config.load()
    auth = Authenticator(config.api_key or "default-secret")

    print(f"Starting server on port {config.port}")

if __name__ == "__main__":
    main()
"#,
        );

        codebase.add_file(
            "src/config.py",
            r#""""Configuration module."""

import os
from dataclasses import dataclass
from typing import Optional

@dataclass
class Config:
    """Application configuration."""

    port: int = 8000
    database_url: str = "postgres://localhost/test"
    api_key: Optional[str] = None

    @classmethod
    def load(cls) -> "Config":
        """Load configuration from environment."""
        return cls(
            port=int(os.getenv("PORT", "8000")),
            database_url=os.getenv("DATABASE_URL", "postgres://localhost/test"),
            api_key=os.getenv("API_KEY"),
        )
"#,
        );

        codebase.add_file(
            "src/auth.py",
            r#""""Authentication module."""

from dataclasses import dataclass
from typing import Optional

class AuthenticationError(Exception):
    """Raised when authentication fails."""
    pass

@dataclass
class User:
    """Represents an authenticated user."""
    id: int
    username: str
    email: Optional[str] = None

class Authenticator:
    """Handles user authentication."""

    def __init__(self, secret: str) -> None:
        self._secret = secret

    def authenticate(self, token: str) -> User:
        """Authenticate a user with a token.

        Args:
            token: The authentication token.

        Returns:
            The authenticated user.

        Raises:
            AuthenticationError: If authentication fails.
        """
        if not token:
            raise AuthenticationError("Token is required")

        if token.startswith("valid_"):
            return User(
                id=1,
                username="authenticated_user",
                email="user@example.com",
            )

        raise AuthenticationError("Invalid token")

    def generate_token(self, user: User) -> str:
        """Generate a new token for a user."""
        return f"valid_{user.id}_{self._secret[:8]}"
"#,
        );

        codebase
    }
}

/// Timing results for workflow steps
#[derive(Debug, Clone)]
pub struct WorkflowTiming {
    pub step_name: String,
    pub duration: Duration,
    pub success: bool,
}

/// Tracks timing for a workflow
pub struct WorkflowTimer {
    steps: Vec<WorkflowTiming>,
    start: Instant,
    current_step: Option<(String, Instant)>,
}

impl WorkflowTimer {
    pub fn new() -> Self {
        Self {
            steps: Vec::new(),
            start: Instant::now(),
            current_step: None,
        }
    }

    pub fn start_step(&mut self, name: &str) {
        self.current_step = Some((name.to_string(), Instant::now()));
    }

    pub fn end_step(&mut self, success: bool) {
        if let Some((name, start)) = self.current_step.take() {
            self.steps.push(WorkflowTiming {
                step_name: name,
                duration: start.elapsed(),
                success,
            });
        }
    }

    pub fn total_duration(&self) -> Duration {
        self.start.elapsed()
    }

    pub fn steps(&self) -> &[WorkflowTiming] {
        &self.steps
    }

    pub fn all_succeeded(&self) -> bool {
        self.steps.iter().all(|s| s.success)
    }
}

impl Default for WorkflowTimer {
    fn default() -> Self {
        Self::new()
    }
}

/// Search quality assertion
pub fn assert_search_quality(
    results: &[serde_json::Value],
    expected_file_pattern: &str,
    min_score: f32,
) -> Result<(), String> {
    if results.is_empty() {
        return Err("No search results returned".to_string());
    }

    // Check if any result matches the expected pattern
    let found = results.iter().any(|r| {
        r.get("file")
            .or(r.get("file_path"))
            .and_then(|f| f.as_str())
            .map(|f| f.contains(expected_file_pattern))
            .unwrap_or(false)
    });

    if !found {
        return Err(format!(
            "No result matching pattern '{}' found",
            expected_file_pattern
        ));
    }

    // Check score threshold
    let max_score = results
        .iter()
        .filter_map(|r| r.get("score").and_then(|s| s.as_f64()))
        .fold(0.0f64, f64::max) as f32;

    if max_score < min_score {
        return Err(format!(
            "Max score {} below threshold {}",
            max_score, min_score
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_e2e_config_default() {
        let config = E2ETestConfig::default();
        assert!(!config.qdrant_url.is_empty());
        assert!(!config.embedding_url.is_empty());
    }

    #[test]
    fn test_test_codebase_rust() {
        let codebase = TestCodebase::rust_project();
        assert!(!codebase.files.is_empty());
        assert!(codebase.files.iter().any(|f| f.path.ends_with("main.rs")));
        assert!(codebase.files.iter().any(|f| f.path.ends_with("auth.rs")));
    }

    #[test]
    fn test_test_codebase_typescript() {
        let codebase = TestCodebase::typescript_project();
        assert!(!codebase.files.is_empty());
        assert!(codebase.files.iter().any(|f| f.path.ends_with("index.ts")));
    }

    #[test]
    fn test_test_codebase_python() {
        let codebase = TestCodebase::python_project();
        assert!(!codebase.files.is_empty());
        assert!(codebase.files.iter().any(|f| f.path.ends_with("main.py")));
    }

    #[test]
    fn test_workflow_timer() {
        let mut timer = WorkflowTimer::new();

        timer.start_step("index");
        std::thread::sleep(Duration::from_millis(10));
        timer.end_step(true);

        timer.start_step("search");
        std::thread::sleep(Duration::from_millis(10));
        timer.end_step(true);

        assert_eq!(timer.steps().len(), 2);
        assert!(timer.all_succeeded());
        assert!(timer.total_duration() >= Duration::from_millis(20));
    }

    #[test]
    fn test_assert_search_quality() {
        let results = vec![
            serde_json::json!({
                "file": "src/auth.rs",
                "score": 0.95
            }),
            serde_json::json!({
                "file": "src/config.rs",
                "score": 0.80
            }),
        ];

        assert!(assert_search_quality(&results, "auth", 0.9).is_ok());
        assert!(assert_search_quality(&results, "nonexistent", 0.5).is_err());
        assert!(assert_search_quality(&results, "auth", 0.99).is_err());
    }
}
