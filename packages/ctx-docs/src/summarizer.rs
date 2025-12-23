//! Documentation summarizer
//!
//! Generates comprehensive summaries from indexed documentation:
//! - Section-by-section summarization for large documentation
//! - Markdown output with table of contents
//! - LLM-powered summary generation

use anyhow::{Context, Result};
use async_openai::config::OpenAIConfig;
use async_openai::types::{
    ChatCompletionRequestMessage, ChatCompletionRequestSystemMessageArgs,
    ChatCompletionRequestUserMessageArgs, CreateChatCompletionRequestArgs,
};
use async_openai::Client;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;

use ctx_core::config::Config;

use super::search::{DocsSearchEngine, DocsSearchResult};

/// A comprehensive documentation summary
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocsSummary {
    /// Library/documentation name
    pub name: String,

    /// Overall summary of the documentation
    pub overview: String,

    /// Section summaries keyed by section name
    pub sections: Vec<SectionSummary>,

    /// Table of contents
    pub toc: Vec<TocEntry>,
}

/// Summary of a single section
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectionSummary {
    /// Section title
    pub title: String,

    /// Section path/hierarchy (e.g., "Getting Started > Installation")
    pub path: Option<String>,

    /// Summary content
    pub summary: String,

    /// Key points extracted from this section
    pub key_points: Vec<String>,
}

/// Table of contents entry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TocEntry {
    /// Entry title
    pub title: String,

    /// Nesting level (1-based)
    pub level: u32,
}

/// Documentation summarizer service
pub struct DocsSummarizer {
    config: Config,
    search_engine: DocsSearchEngine,
    llm_client: Client<OpenAIConfig>,
}

impl DocsSummarizer {
    /// Create a new summarizer
    pub async fn new(config: Config) -> Result<Self> {
        let search_engine = DocsSearchEngine::new(config.clone()).await?;

        let chat_config = config
            .chat
            .as_ref()
            .context("Chat configuration required for summarization")?;

        let mut openai_config = OpenAIConfig::new();
        if let Some(ref api_base) = chat_config.api_base {
            openai_config = openai_config.with_api_base(api_base);
        }
        if let Some(ref api_key) = chat_config.api_key {
            openai_config = openai_config.with_api_key(api_key);
        }

        let llm_client = Client::with_config(openai_config);

        Ok(Self {
            config,
            search_engine,
            llm_client,
        })
    }

    /// Generate a comprehensive summary for a documentation collection
    pub async fn summarize(&self, collection_name: &str) -> Result<DocsSummary> {
        // Retrieve all chunks from the collection for analysis
        let all_results = self
            .search_engine
            .search(collection_name, "*", 1000)
            .await?;

        if all_results.is_empty() {
            anyhow::bail!("No documentation found in collection '{}'", collection_name);
        }

        // Group results by section
        let sections = self.group_by_section(&all_results);

        // Generate section summaries
        let mut section_summaries = Vec::new();
        for (section_name, section_content) in &sections {
            let summary = self
                .summarize_section(section_name, section_content)
                .await?;
            section_summaries.push(summary);
        }

        // Generate overall summary
        let overview = self
            .generate_overview(collection_name, &section_summaries)
            .await?;

        // Build table of contents
        let toc = self.build_toc(&section_summaries);

        Ok(DocsSummary {
            name: collection_name.to_string(),
            overview,
            sections: section_summaries,
            toc,
        })
    }

    /// Generate a comprehensive summary with streaming output for the overview
    pub async fn summarize_streaming(
        &self,
        collection_name: &str,
        writer: &mut dyn Write,
    ) -> Result<DocsSummary> {
        let all_results = self
            .search_engine
            .search(collection_name, "*", 1000)
            .await?;

        if all_results.is_empty() {
            anyhow::bail!("No documentation found in collection '{}'", collection_name);
        }

        let sections = self.group_by_section(&all_results);

        let mut section_summaries = Vec::new();
        for (section_name, section_content) in &sections {
            let summary = self
                .summarize_section(section_name, section_content)
                .await?;
            section_summaries.push(summary);
        }

        // Stream the overview generation
        let overview = self
            .generate_overview_streaming(collection_name, &section_summaries, writer)
            .await?;

        let toc = self.build_toc(&section_summaries);

        Ok(DocsSummary {
            name: collection_name.to_string(),
            overview,
            sections: section_summaries,
            toc,
        })
    }

    /// Group search results by section/header hierarchy
    fn group_by_section(&self, results: &[DocsSearchResult]) -> HashMap<String, Vec<String>> {
        let mut sections: HashMap<String, Vec<String>> = HashMap::new();

        for result in results {
            let section_key = result
                .current_section
                .clone()
                .or_else(|| result.title.clone())
                .unwrap_or_else(|| "General".to_string());

            sections
                .entry(section_key)
                .or_default()
                .push(result.content.clone());
        }

        sections
    }

    /// Summarize a single section
    async fn summarize_section(
        &self,
        section_name: &str,
        contents: &[String],
    ) -> Result<SectionSummary> {
        let combined_content = contents.join("\n\n---\n\n");

        // Truncate if too long for context window
        let truncated_content = if combined_content.len() > 12000 {
            format!("{}...\n\n[Content truncated]", &combined_content[..12000])
        } else {
            combined_content
        };

        let chat_config = self.config.chat.as_ref().unwrap();

        let system_message = ChatCompletionRequestSystemMessageArgs::default()
            .content(
                "You are a technical documentation summarizer. \
                 Create concise, informative summaries that capture key concepts, \
                 API details, and practical usage information. \
                 Extract 3-5 key points as bullet items.",
            )
            .build()?;

        let user_message = ChatCompletionRequestUserMessageArgs::default()
            .content(format!(
                "Summarize this documentation section titled '{}':\n\n{}\n\n\
                 Provide:\n\
                 1. A 2-3 sentence summary\n\
                 2. 3-5 key points as a bullet list",
                section_name, truncated_content
            ))
            .build()?;

        let request = CreateChatCompletionRequestArgs::default()
            .model(&chat_config.model)
            .messages(vec![
                ChatCompletionRequestMessage::System(system_message),
                ChatCompletionRequestMessage::User(user_message),
            ])
            .temperature(0.3)
            .build()?;

        let response = self.llm_client.chat().create(request).await?;

        let response_text = response
            .choices
            .first()
            .and_then(|c| c.message.content.clone())
            .unwrap_or_else(|| format!("Summary of {} section.", section_name));

        // Parse key points from response
        let (summary, key_points) = parse_summary_response(&response_text);

        Ok(SectionSummary {
            title: section_name.to_string(),
            path: None,
            summary,
            key_points,
        })
    }

    /// Generate overall documentation summary
    async fn generate_overview(&self, name: &str, sections: &[SectionSummary]) -> Result<String> {
        let sections_overview: String = sections
            .iter()
            .map(|s| format!("- **{}**: {}", s.title, s.summary))
            .collect::<Vec<_>>()
            .join("\n");

        let chat_config = self.config.chat.as_ref().unwrap();

        let system_message = ChatCompletionRequestSystemMessageArgs::default()
            .content(
                "You are a technical documentation summarizer. \
                 Create a high-level overview that helps developers quickly understand \
                 what this library/tool does and its main capabilities.",
            )
            .build()?;

        let user_message = ChatCompletionRequestUserMessageArgs::default()
            .content(format!(
                "Create a comprehensive overview for the '{}' documentation based on these section summaries:\n\n{}\n\n\
                 Provide a 3-4 paragraph overview suitable for developers encountering this library for the first time.",
                name, sections_overview
            ))
            .build()?;

        let request = CreateChatCompletionRequestArgs::default()
            .model(&chat_config.model)
            .messages(vec![
                ChatCompletionRequestMessage::System(system_message),
                ChatCompletionRequestMessage::User(user_message),
            ])
            .temperature(0.3)
            .build()?;

        let response = self.llm_client.chat().create(request).await?;

        let overview = response
            .choices
            .first()
            .and_then(|c| c.message.content.clone())
            .unwrap_or_else(|| format!("Documentation for {}.", name));

        Ok(overview)
    }

    /// Generate overall documentation summary with streaming output
    async fn generate_overview_streaming(
        &self,
        name: &str,
        sections: &[SectionSummary],
        writer: &mut dyn Write,
    ) -> Result<String> {
        let sections_overview: String = sections
            .iter()
            .map(|s| format!("- **{}**: {}", s.title, s.summary))
            .collect::<Vec<_>>()
            .join("\n");

        let chat_config = self.config.chat.as_ref().unwrap();

        let system_message = ChatCompletionRequestSystemMessageArgs::default()
            .content(
                "You are a technical documentation summarizer. \
                 Create a high-level overview that helps developers quickly understand \
                 what this library/tool does and its main capabilities.",
            )
            .build()?;

        let user_message = ChatCompletionRequestUserMessageArgs::default()
            .content(format!(
                "Create a comprehensive overview for the '{}' documentation based on these section summaries:\n\n{}\n\n\
                 Provide a 3-4 paragraph overview suitable for developers encountering this library for the first time.",
                name, sections_overview
            ))
            .build()?;

        let request = CreateChatCompletionRequestArgs::default()
            .model(&chat_config.model)
            .messages(vec![
                ChatCompletionRequestMessage::System(system_message),
                ChatCompletionRequestMessage::User(user_message),
            ])
            .temperature(0.3)
            .stream(true)
            .build()?;

        let mut stream = self.llm_client.chat().create_stream(request).await?;
        let mut full_overview = String::new();

        while let Some(result) = stream.next().await {
            match result {
                Ok(response) => {
                    for choice in response.choices {
                        if let Some(content) = choice.delta.content {
                            full_overview.push_str(&content);
                            let _ = writer.write_all(content.as_bytes());
                            let _ = writer.flush();
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("Stream error: {}", e);
                    break;
                }
            }
        }

        if full_overview.is_empty() {
            full_overview = format!("Documentation for {}.", name);
        }

        Ok(full_overview)
    }

    /// Build table of contents from section summaries
    fn build_toc(&self, sections: &[SectionSummary]) -> Vec<TocEntry> {
        sections
            .iter()
            .map(|s| TocEntry {
                title: s.title.clone(),
                level: 1,
            })
            .collect()
    }
}

/// Parse LLM response into summary and key points
fn parse_summary_response(response: &str) -> (String, Vec<String>) {
    let mut summary = String::new();
    let mut key_points = Vec::new();
    let mut in_key_points = false;

    for line in response.lines() {
        let trimmed = line.trim();

        if trimmed.starts_with('-') || trimmed.starts_with('•') || trimmed.starts_with('*') {
            in_key_points = true;
            let point = trimmed
                .trim_start_matches('-')
                .trim_start_matches('•')
                .trim_start_matches('*')
                .trim();
            if !point.is_empty() {
                key_points.push(point.to_string());
            }
        } else if !in_key_points && !trimmed.is_empty() {
            if !summary.is_empty() {
                summary.push(' ');
            }
            summary.push_str(trimmed);
        }
    }

    // If no key points found, use first few sentences as summary
    if key_points.is_empty() && summary.is_empty() {
        summary = response.lines().take(3).collect::<Vec<_>>().join(" ");
    }

    (summary, key_points)
}

impl DocsSummary {
    /// Format the summary as markdown
    pub fn to_markdown(&self) -> String {
        let mut output = String::new();

        // Title
        output.push_str(&format!("# {} Documentation Summary\n\n", self.name));

        // Table of Contents
        output.push_str("## Table of Contents\n\n");
        for entry in &self.toc {
            let indent = "  ".repeat((entry.level - 1) as usize);
            output.push_str(&format!(
                "{}- [{}](#{})\n",
                indent,
                entry.title,
                slugify(&entry.title)
            ));
        }
        output.push('\n');

        // Overview
        output.push_str("## Overview\n\n");
        output.push_str(&self.overview);
        output.push_str("\n\n");

        // Sections
        output.push_str("## Sections\n\n");
        for section in &self.sections {
            output.push_str(&format!("### {}\n\n", section.title));

            if let Some(ref path) = section.path {
                output.push_str(&format!("*Path: {}*\n\n", path));
            }

            output.push_str(&section.summary);
            output.push_str("\n\n");

            if !section.key_points.is_empty() {
                output.push_str("**Key Points:**\n\n");
                for point in &section.key_points {
                    output.push_str(&format!("- {}\n", point));
                }
                output.push('\n');
            }
        }

        output
    }
}

/// Convert title to URL slug
fn slugify(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_summary_response() {
        let response = r#"
This is a great library for doing things.
It helps with X and Y.

- Key point one about the API
- Key point two about configuration
- Key point three about usage
"#;

        let (summary, points) = parse_summary_response(response);

        assert!(summary.contains("great library"));
        assert_eq!(points.len(), 3);
        assert!(points[0].contains("API"));
    }

    #[test]
    fn test_slugify() {
        assert_eq!(slugify("Getting Started"), "getting-started");
        assert_eq!(slugify("API Reference (v2)"), "api-reference-v2");
    }

    #[test]
    fn test_docs_summary_to_markdown() {
        let summary = DocsSummary {
            name: "TestLib".to_string(),
            overview: "TestLib is awesome.".to_string(),
            sections: vec![SectionSummary {
                title: "Installation".to_string(),
                path: None,
                summary: "How to install.".to_string(),
                key_points: vec!["Use npm".to_string()],
            }],
            toc: vec![TocEntry {
                title: "Installation".to_string(),
                level: 1,
            }],
        };

        let md = summary.to_markdown();
        assert!(md.contains("# TestLib Documentation Summary"));
        assert!(md.contains("## Table of Contents"));
        assert!(md.contains("### Installation"));
    }
}
