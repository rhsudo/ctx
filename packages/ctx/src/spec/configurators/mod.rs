//! Slash command configurators for AI tools.

mod base;
mod claude;
mod codex;
mod copilot;

pub use base::Configurator;
pub use claude::ClaudeConfigurator;
pub use codex::CodexConfigurator;
pub use copilot::CopilotConfigurator;
