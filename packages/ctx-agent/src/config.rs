//! Agent configuration module

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

use crate::processing::ProcessingConfig;

/// Configuration for the AI agent
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    /// OpenAI model to use (default: "gpt-4o")
    #[serde(default = "default_model")]
    pub model: String,

    /// Maximum number of tool call iterations (default: 20)
    #[serde(default = "default_max_iterations")]
    pub max_iterations: usize,

    /// API base URL for OpenAI-compatible endpoints
    /// If not set, uses OpenAI's default API
    #[serde(default)]
    pub base_url: Option<String>,

    /// API key (can also be set via OPENAI_API_KEY env var)
    #[serde(default)]
    pub api_key: Option<String>,

    /// System prompt for the agent
    #[serde(default = "default_system_prompt")]
    pub system_prompt: String,

    /// Validator configuration per language extension
    #[serde(default)]
    pub validators: HashMap<String, ValidatorConfig>,

    /// Root directory for agent operations
    #[serde(default)]
    pub root_dir: Option<PathBuf>,

    /// Processing workflow configuration
    #[serde(default)]
    pub processing: ProcessingConfig,
}

/// Validator configuration for a language
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidatorConfig {
    /// Command to check for errors (e.g., "cargo check")
    pub check: Option<String>,

    /// Command to check formatting (e.g., "cargo fmt --check")
    pub format_check: Option<String>,
}

impl Default for AgentConfig {
    fn default() -> Self {
        let mut validators = HashMap::new();
        validators.insert(
            "rust".to_string(),
            ValidatorConfig {
                check: Some("cargo check".to_string()),
                format_check: Some("cargo fmt --check".to_string()),
            },
        );

        Self {
            model: default_model(),
            max_iterations: default_max_iterations(),
            base_url: None,
            api_key: None,
            system_prompt: default_system_prompt(),
            validators,
            root_dir: None,
            processing: ProcessingConfig::default(),
        }
    }
}

fn default_model() -> String {
    "gpt-4o".to_string()
}

fn default_max_iterations() -> usize {
    20
}

fn default_system_prompt() -> String {
    r#"You are an AI code assistant that helps modify source code files. You have access to tools for reading files, searching code, and understanding the codebase.

When given an instruction:
1. First understand the current code structure using the available tools
2. Plan your changes carefully
3. Make targeted modifications to achieve the requested outcome
4. Ensure your changes are syntactically correct and follow the existing code style

Available tools allow you to:
- Read file contents
- Search the codebase for relevant code
- List files in directories
- Query code structure

When you're ready to apply changes, output the complete modified file content.
Focus on making minimal, targeted changes that accomplish the user's request."#
        .to_string()
}

/// System prompt optimized for autonomous file discovery and modification
pub fn script_system_prompt() -> String {
    r#"You are an AI code agent that autonomously discovers and modifies code based on natural language instructions. You have full access to the codebase through search, read, and write tools.

Your approach:
1. **Discover**: Use search_code and grep_code to find relevant files. Use list_files to explore the directory structure.
2. **Understand**: Read the files you need to modify to understand their structure and context.
3. **Plan**: Identify all files that need changes to accomplish the task.
4. **Execute**: Make targeted modifications using write_file. Always read a file before modifying it.
5. **Verify**: After making changes, verify the modifications are correct and complete.

Guidelines:
- Always use the search tools first to discover relevant files rather than guessing paths
- Read files before modifying them to understand the existing code
- Make minimal, focused changes that accomplish the instruction
- Follow the existing code style and conventions in each file
- Handle edge cases and error conditions appropriately
- Use create_todo to track complex multi-step tasks if needed

You operate autonomously - discover files, make changes, and report what you've done when complete."#
        .to_string()
}

impl AgentConfig {
    /// Load configuration from ctx-core Config's agent section
    pub fn from_ctx_config(config: &ctx_core::config::Config) -> Self {
        let agent_config = &config.agent;

        // Build validators map
        let mut validators = HashMap::new();

        // Default Rust validator
        let rust_validator = agent_config
            .validators
            .rust
            .as_ref()
            .map(|v| ValidatorConfig {
                check: v.check.clone(),
                format_check: v.format_check.clone(),
            })
            .unwrap_or_else(|| ValidatorConfig {
                check: Some("cargo check".to_string()),
                format_check: Some("cargo fmt --check".to_string()),
            });
        validators.insert("rust".to_string(), rust_validator);

        // Python validator if configured
        if let Some(ref py) = agent_config.validators.python {
            validators.insert(
                "python".to_string(),
                ValidatorConfig {
                    check: py.check.clone(),
                    format_check: py.format_check.clone(),
                },
            );
        }

        // TypeScript validator if configured
        if let Some(ref ts) = agent_config.validators.typescript {
            validators.insert(
                "typescript".to_string(),
                ValidatorConfig {
                    check: ts.check.clone(),
                    format_check: ts.format_check.clone(),
                },
            );
        }

        // Get base_url and api_key from agent config or fall back to chat config
        let base_url = agent_config.base_url.clone().or_else(|| {
            config.chat.as_ref().and_then(|c| c.api_base.clone())
        });

        let api_key = agent_config.api_key.clone().or_else(|| {
            config.chat.as_ref().and_then(|c| c.api_key.clone())
        });

        // Convert processing config
        let processing = ProcessingConfig {
            enabled: agent_config.processing.enabled,
            file_path: PathBuf::from(&agent_config.processing.file_path),
            archive_dir: PathBuf::from(&agent_config.processing.archive_dir),
            auto_archive: agent_config.processing.auto_archive,
        };

        Self {
            model: agent_config.model.clone(),
            max_iterations: agent_config.max_iterations,
            base_url,
            api_key,
            system_prompt: default_system_prompt(),
            validators,
            root_dir: None,
            processing,
        }
    }

    /// Get validator config for a file extension
    pub fn get_validator(&self, extension: &str) -> Option<&ValidatorConfig> {
        let lang = match extension {
            "rs" => "rust",
            "py" => "python",
            "ts" | "tsx" => "typescript",
            "js" | "jsx" => "javascript",
            "go" => "go",
            _ => extension,
        };
        self.validators.get(lang)
    }
}
