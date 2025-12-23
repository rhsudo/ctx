//! Interactive prompts for spec operations.

use anyhow::Result;
use dialoguer::{theme::ColorfulTheme, MultiSelect};

/// Available AI tools for slash command generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiTool {
    /// Claude Code
    ClaudeCode,
    /// GitHub Copilot
    Copilot,
    /// OpenAI Codex
    Codex,
}

impl AiTool {
    /// Get the tool name.
    pub fn name(&self) -> &'static str {
        match self {
            AiTool::ClaudeCode => "claude-code",
            AiTool::Copilot => "copilot",
            AiTool::Codex => "codex",
        }
    }

    /// Get the display name.
    pub fn display_name(&self) -> &'static str {
        match self {
            AiTool::ClaudeCode => "Claude Code",
            AiTool::Copilot => "GitHub Copilot",
            AiTool::Codex => "OpenAI Codex",
        }
    }

    /// All available tools.
    pub fn all() -> Vec<AiTool> {
        vec![AiTool::ClaudeCode, AiTool::Copilot, AiTool::Codex]
    }

    /// Parse from string.
    pub fn parse(s: &str) -> Option<AiTool> {
        match s.to_lowercase().as_str() {
            "claude-code" | "claude" => Some(AiTool::ClaudeCode),
            "copilot" | "github-copilot" => Some(AiTool::Copilot),
            "codex" | "openai-codex" => Some(AiTool::Codex),
            _ => None,
        }
    }
}

/// Interactive tool selector.
pub struct ToolSelector;

impl ToolSelector {
    /// Prompt user to select AI tools interactively.
    pub fn select_tools(preselected: &[AiTool]) -> Result<Vec<AiTool>> {
        let tools = AiTool::all();
        let items: Vec<&str> = tools.iter().map(|t| t.display_name()).collect();

        // Determine which items should be pre-selected
        let defaults: Vec<bool> = tools
            .iter()
            .map(|t| preselected.contains(t) || preselected.is_empty())
            .collect();

        let selections = MultiSelect::with_theme(&ColorfulTheme::default())
            .with_prompt("Select AI tools to configure (Space to toggle, Enter to confirm)")
            .items(&items)
            .defaults(&defaults)
            .interact()?;

        let selected: Vec<AiTool> = selections.into_iter().map(|i| tools[i]).collect();

        Ok(selected)
    }

    /// Parse tools from comma-separated string.
    pub fn parse_tools_string(input: &str) -> Vec<AiTool> {
        input
            .split(',')
            .filter_map(|s| AiTool::parse(s.trim()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_tools_string() {
        let tools = ToolSelector::parse_tools_string("claude-code,copilot");
        assert_eq!(tools.len(), 2);
        assert!(tools.contains(&AiTool::ClaudeCode));
        assert!(tools.contains(&AiTool::Copilot));
    }

    #[test]
    fn test_tool_parse() {
        assert_eq!(AiTool::parse("claude-code"), Some(AiTool::ClaudeCode));
        assert_eq!(AiTool::parse("COPILOT"), Some(AiTool::Copilot));
        assert_eq!(AiTool::parse("unknown"), None);
    }
}
