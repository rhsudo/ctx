//! Documentation generation engine
//!
//! Implements an agentic documentation generator that:
//! 1. Analyzes the indexed codebase structure
//! 2. Plans documentation sections based on codebase and existing docs
//! 3. Uses tool-calling to search code and gather context
//! 4. Generates or enhances documentation sections
//! 5. Outputs mdbook-compatible markdown

use anyhow::{Context, Result};
use async_openai::{
    config::OpenAIConfig,
    types::{
        ChatCompletionRequestAssistantMessageArgs, ChatCompletionRequestMessage,
        ChatCompletionRequestSystemMessageArgs, ChatCompletionRequestUserMessageArgs,
        ChatCompletionTool, ChatCompletionToolArgs, ChatCompletionToolType,
        CreateChatCompletionRequestArgs, FunctionObjectArgs,
    },
    Client,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

use ctx_core::config::ChatConfig;
use ctx_search::SearchEngine;

use super::analyzer::{CodebaseAnalyzer, CodebaseStructure};
use super::mdbook::MdbookProject;
use super::progress::DocgenProgress;

/// Types of documentation sections
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum SectionType {
    Overview,
    GettingStarted,
    Architecture,
    ApiReference,
    Examples,
    Contributing,
    Custom(String),
}

impl SectionType {
    pub fn as_str(&self) -> &str {
        match self {
            SectionType::Overview => "overview",
            SectionType::GettingStarted => "getting-started",
            SectionType::Architecture => "architecture",
            SectionType::ApiReference => "api-reference",
            SectionType::Examples => "examples",
            SectionType::Contributing => "contributing",
            SectionType::Custom(name) => name,
        }
    }

    pub fn title(&self) -> &str {
        match self {
            SectionType::Overview => "Overview",
            SectionType::GettingStarted => "Getting Started",
            SectionType::Architecture => "Architecture",
            SectionType::ApiReference => "API Reference",
            SectionType::Examples => "Examples",
            SectionType::Contributing => "Contributing",
            SectionType::Custom(name) => name,
        }
    }

    pub fn filename(&self) -> String {
        format!("{}.md", self.as_str())
    }

    pub fn parse(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "overview" => SectionType::Overview,
            "getting-started" | "gettingstarted" | "quickstart" => SectionType::GettingStarted,
            "architecture" | "design" => SectionType::Architecture,
            "api-reference" | "api" | "apireference" => SectionType::ApiReference,
            "examples" => SectionType::Examples,
            "contributing" => SectionType::Contributing,
            other => SectionType::Custom(other.to_string()),
        }
    }

    pub fn all_standard() -> Vec<SectionType> {
        vec![
            SectionType::Overview,
            SectionType::GettingStarted,
            SectionType::Architecture,
            SectionType::ApiReference,
            SectionType::Examples,
        ]
    }
}

/// A planned documentation section
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectionPlan {
    pub section_type: SectionType,
    pub title: String,
    pub path: String,
    pub action: SectionAction,
    pub description: String,
}

/// Action to take for a section
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum SectionAction {
    Generate,
    Enhance,
    Skip,
}

/// The documentation plan
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocgenPlan {
    pub sections: Vec<SectionPlan>,
    pub project_name: String,
    pub project_description: Option<String>,
}

/// Result of documentation generation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocgenResult {
    pub output_path: String,
    pub sections_generated: Vec<GeneratedSection>,
    pub sections_enhanced: Vec<EnhancedSection>,
    pub total_word_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratedSection {
    pub name: String,
    pub path: String,
    pub word_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnhancedSection {
    pub name: String,
    pub path: String,
    pub words_added: usize,
}

const PLANNING_SYSTEM_PROMPT: &str = r#"You are a documentation planning assistant. Your task is to analyze a codebase structure and existing documentation to create a documentation plan.

Given:
- Codebase structure (modules, public items, entry points)
- Existing documentation (if any)

Create a plan that:
1. Identifies which sections need to be created
2. Identifies which existing sections need enhancement
3. Prioritizes sections by importance

Output a JSON object with this structure:
{
  "sections": [
    {
      "section_type": "overview|getting-started|architecture|api-reference|examples|contributing",
      "title": "Human readable title",
      "action": "generate|enhance|skip",
      "description": "Brief description of what this section should cover"
    }
  ]
}

Guidelines:
- Always include Overview and Getting Started for new projects
- Include Architecture if the codebase has multiple modules
- Include API Reference if there are public functions/structs
- Include Examples if there are example files or tests
- Mark sections as "enhance" if they exist but are incomplete
- Mark sections as "skip" if they're already comprehensive"#;

const SECTION_SYSTEM_PROMPT: &str = r#"You are a technical documentation writer. Your task is to write documentation for a software project based on code analysis.

You have access to these tools:
- `search_code`: Search the codebase for relevant code
- `get_file`: Read a specific file's content

Guidelines for writing documentation:
- Be clear, concise, and accurate
- Include code examples when relevant
- Reference actual file paths and function names from the codebase
- Use proper markdown formatting
- Structure content with clear headings
- Explain concepts before showing code
- Link related concepts together

Do NOT:
- Make up features or APIs that don't exist
- Include placeholder text like "TODO" or "coming soon"
- Be overly verbose or repetitive"#;

/// Engine for generating documentation from an indexed codebase
pub struct DocgenEngine {
    client: Client<OpenAIConfig>,
    config: ChatConfig,
    search_engine: Arc<SearchEngine>,
    index_name: String,
    progress: DocgenProgress,
    force: bool,
    dry_run: bool,
}

impl DocgenEngine {
    pub fn new(
        chat_config: ChatConfig,
        search_engine: Arc<SearchEngine>,
        index_name: String,
        verbose: bool,
        force: bool,
        dry_run: bool,
    ) -> Result<Self> {
        let mut openai_config = OpenAIConfig::default();

        if let Some(ref api_base) = chat_config.api_base {
            openai_config = openai_config.with_api_base(api_base);
        }

        if let Some(ref api_key) = chat_config.api_key {
            openai_config = openai_config.with_api_key(api_key);
        }

        let http_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(300))
            .build()?;

        let client = Client::with_config(openai_config).with_http_client(http_client);

        Ok(Self {
            client,
            config: chat_config,
            search_engine,
            index_name,
            progress: DocgenProgress::new(verbose),
            force,
            dry_run,
        })
    }

    /// Generate documentation for the indexed codebase
    pub async fn generate(
        &mut self,
        output_path: &str,
        sections: Option<Vec<String>>,
    ) -> Result<DocgenResult> {
        // Step 1: Analyze codebase structure
        let analyzer = CodebaseAnalyzer::new(self.search_engine.clone());
        let structure = analyzer
            .analyze(&self.index_name)
            .await
            .context("Failed to analyze codebase")?;

        self.progress
            .analyzing(structure.modules.len(), structure.total_public_items);

        // Step 2: Load or create mdbook project
        let mut mdbook = MdbookProject::new(output_path).await?;
        let existing_docs = if mdbook.exists() {
            Some(mdbook.chapter_paths())
        } else {
            None
        };

        // Step 3: Create documentation plan
        let plan = self
            .create_plan(&structure, existing_docs.as_ref(), sections)
            .await?;

        let section_names: Vec<String> = plan
            .sections
            .iter()
            .filter(|s| s.action != SectionAction::Skip)
            .map(|s| s.title.clone())
            .collect();
        self.progress.planning(&section_names);

        if self.dry_run {
            return Ok(DocgenResult {
                output_path: output_path.to_string(),
                sections_generated: plan
                    .sections
                    .iter()
                    .filter(|s| s.action == SectionAction::Generate)
                    .map(|s| GeneratedSection {
                        name: s.title.clone(),
                        path: s.path.clone(),
                        word_count: 0,
                    })
                    .collect(),
                sections_enhanced: plan
                    .sections
                    .iter()
                    .filter(|s| s.action == SectionAction::Enhance)
                    .map(|s| EnhancedSection {
                        name: s.title.clone(),
                        path: s.path.clone(),
                        words_added: 0,
                    })
                    .collect(),
                total_word_count: 0,
            });
        }

        // Step 4: Create mdbook scaffold if needed
        if !mdbook.exists() {
            let authors = vec!["Generated by ctx docgen".to_string()];
            mdbook.create_scaffold(&plan.project_name, &authors).await?;
        }

        // Step 5: Generate/enhance each section
        let mut sections_generated = Vec::new();
        let mut sections_enhanced = Vec::new();
        let mut total_word_count = 0;

        for section_plan in &plan.sections {
            match section_plan.action {
                SectionAction::Generate => {
                    self.progress
                        .generating(&section_plan.title, &section_plan.description);

                    let content = self.generate_section(&structure, section_plan).await?;

                    let word_count = content.split_whitespace().count();
                    total_word_count += word_count;

                    mdbook
                        .add_chapter(&section_plan.title, &section_plan.path, &content)
                        .await?;

                    self.progress
                        .section_complete(&section_plan.title, word_count);

                    sections_generated.push(GeneratedSection {
                        name: section_plan.title.clone(),
                        path: section_plan.path.clone(),
                        word_count,
                    });
                }
                SectionAction::Enhance => {
                    self.progress
                        .enhancing(&section_plan.title, &section_plan.description);

                    let existing_content = mdbook.read_chapter(&section_plan.path).await?;
                    let existing_word_count = existing_content.split_whitespace().count();

                    let enhanced_content = self
                        .enhance_section(&structure, section_plan, &existing_content)
                        .await?;

                    let new_word_count = enhanced_content.split_whitespace().count();
                    let words_added = new_word_count.saturating_sub(existing_word_count);
                    total_word_count += words_added;

                    mdbook
                        .update_chapter(&section_plan.path, &enhanced_content)
                        .await?;

                    self.progress
                        .enhance_complete(&section_plan.title, words_added);

                    sections_enhanced.push(EnhancedSection {
                        name: section_plan.title.clone(),
                        path: section_plan.path.clone(),
                        words_added,
                    });
                }
                SectionAction::Skip => {
                    self.progress
                        .verbose(&format!("Skipping {}", section_plan.title));
                }
            }
        }

        self.progress
            .complete(sections_generated.len(), sections_enhanced.len());

        Ok(DocgenResult {
            output_path: output_path.to_string(),
            sections_generated,
            sections_enhanced,
            total_word_count,
        })
    }

    /// Create a documentation plan based on codebase analysis
    async fn create_plan(
        &self,
        structure: &CodebaseStructure,
        existing_docs: Option<&std::collections::HashMap<String, String>>,
        requested_sections: Option<Vec<String>>,
    ) -> Result<DocgenPlan> {
        let structure_summary = CodebaseAnalyzer::summarize_structure(structure);

        let mut prompt = format!("## Codebase Structure\n{}\n\n", structure_summary);

        if let Some(docs) = existing_docs {
            prompt.push_str("## Existing Documentation\n");
            for (path, title) in docs {
                prompt.push_str(&format!("- {} ({})\n", title, path));
            }
            prompt.push('\n');
        } else {
            prompt.push_str("## Existing Documentation\nNo existing documentation found.\n\n");
        }

        if let Some(ref sections) = requested_sections {
            prompt.push_str(&format!(
                "## Requested Sections\nOnly generate these sections: {}\n\n",
                sections.join(", ")
            ));
        }

        if self.force {
            prompt.push_str(
                "Note: Force mode is enabled. Regenerate all sections even if they exist.\n",
            );
        }

        prompt.push_str("Create a documentation plan as JSON.");

        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(PLANNING_SYSTEM_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(prompt)
                .build()?
                .into(),
        ];

        let request = CreateChatCompletionRequestArgs::default()
            .model(&self.config.model)
            .messages(messages)
            .build()?;

        let response = self
            .client
            .chat()
            .create(request)
            .await
            .context("Failed to create documentation plan")?;

        let content = response
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .ok_or_else(|| anyhow::anyhow!("No response from planning"))?;

        // Extract JSON from response (may be wrapped in markdown code blocks)
        let json_str = extract_json(&content)?;
        let plan_data: Value =
            serde_json::from_str(&json_str).context("Failed to parse documentation plan JSON")?;

        let sections: Vec<SectionPlan> = plan_data
            .get("sections")
            .and_then(|s| s.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|s| {
                        let section_type = s
                            .get("section_type")
                            .and_then(|v| v.as_str())
                            .map(SectionType::parse)?;
                        let title = s
                            .get("title")
                            .and_then(|v| v.as_str())
                            .unwrap_or(section_type.title())
                            .to_string();
                        let action_str = s
                            .get("action")
                            .and_then(|v| v.as_str())
                            .unwrap_or("generate");
                        let action = match action_str {
                            "enhance" => SectionAction::Enhance,
                            "skip" => SectionAction::Skip,
                            _ => SectionAction::Generate,
                        };
                        let description = s
                            .get("description")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();

                        Some(SectionPlan {
                            section_type: section_type.clone(),
                            title,
                            path: section_type.filename(),
                            action,
                            description,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        Ok(DocgenPlan {
            sections,
            project_name: structure.name.clone(),
            project_description: structure.description.clone(),
        })
    }

    /// Generate content for a new section
    async fn generate_section(
        &mut self,
        structure: &CodebaseStructure,
        plan: &SectionPlan,
    ) -> Result<String> {
        let section_prompt = self.build_section_prompt(structure, plan);

        let mut messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(SECTION_SYSTEM_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(section_prompt)
                .build()?
                .into(),
        ];

        let tools = vec![self.create_search_tool()?, self.create_get_file_tool()?];
        let mut iterations = 0;

        loop {
            if iterations >= self.config.max_iterations {
                break;
            }

            let request = CreateChatCompletionRequestArgs::default()
                .model(&self.config.model)
                .messages(messages.clone())
                .tools(tools.clone())
                .build()?;

            let response = self
                .client
                .chat()
                .create(request)
                .await
                .context("Failed to generate section")?;

            let choice = response
                .choices
                .into_iter()
                .next()
                .ok_or_else(|| anyhow::anyhow!("No response"))?;

            if let Some(tool_calls) = choice.message.tool_calls {
                for tool_call in tool_calls {
                    let args: Value =
                        serde_json::from_str(&tool_call.function.arguments).unwrap_or_default();

                    let result = self
                        .handle_tool_call(&tool_call.function.name, &args)
                        .await?;

                    messages.push(
                        ChatCompletionRequestAssistantMessageArgs::default()
                            .tool_calls(vec![tool_call.clone()])
                            .build()?
                            .into(),
                    );

                    messages.push(ChatCompletionRequestMessage::Tool(
                        async_openai::types::ChatCompletionRequestToolMessageArgs::default()
                            .tool_call_id(tool_call.id)
                            .content(result)
                            .build()?,
                    ));
                }
                iterations += 1;
            } else {
                return Ok(choice
                    .message
                    .content
                    .unwrap_or_else(|| format!("# {}\n\nDocumentation coming soon.", plan.title)));
            }
        }

        // Request final output after max iterations
        messages.push(
            ChatCompletionRequestUserMessageArgs::default()
                .content("Please provide the final documentation content now in markdown format.")
                .build()?
                .into(),
        );

        let final_request = CreateChatCompletionRequestArgs::default()
            .model(&self.config.model)
            .messages(messages)
            .build()?;

        let final_response = self.client.chat().create(final_request).await?;

        Ok(final_response
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .unwrap_or_else(|| format!("# {}\n\nDocumentation coming soon.", plan.title)))
    }

    /// Enhance existing section content
    async fn enhance_section(
        &mut self,
        structure: &CodebaseStructure,
        plan: &SectionPlan,
        existing_content: &str,
    ) -> Result<String> {
        let enhance_prompt = format!(
            "## Task\nEnhance the existing {} documentation.\n\n\
             ## Existing Content\n```markdown\n{}\n```\n\n\
             ## Codebase Context\n{}\n\n\
             ## Instructions\n\
             - Keep all existing content that is accurate and well-written\n\
             - Add missing information based on the codebase\n\
             - Fix any inaccuracies by cross-referencing with code\n\
             - Improve clarity and structure where needed\n\
             - Do NOT remove human-written custom content\n\n\
             Provide the enhanced documentation in markdown format.",
            plan.title,
            existing_content,
            CodebaseAnalyzer::summarize_structure(structure)
        );

        let mut messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(SECTION_SYSTEM_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(enhance_prompt)
                .build()?
                .into(),
        ];

        let tools = vec![self.create_search_tool()?, self.create_get_file_tool()?];
        let mut iterations = 0;

        loop {
            if iterations >= self.config.max_iterations {
                break;
            }

            let request = CreateChatCompletionRequestArgs::default()
                .model(&self.config.model)
                .messages(messages.clone())
                .tools(tools.clone())
                .build()?;

            let response = self.client.chat().create(request).await?;

            let choice = response
                .choices
                .into_iter()
                .next()
                .ok_or_else(|| anyhow::anyhow!("No response"))?;

            if let Some(tool_calls) = choice.message.tool_calls {
                for tool_call in tool_calls {
                    let args: Value =
                        serde_json::from_str(&tool_call.function.arguments).unwrap_or_default();

                    let result = self
                        .handle_tool_call(&tool_call.function.name, &args)
                        .await?;

                    messages.push(
                        ChatCompletionRequestAssistantMessageArgs::default()
                            .tool_calls(vec![tool_call.clone()])
                            .build()?
                            .into(),
                    );

                    messages.push(ChatCompletionRequestMessage::Tool(
                        async_openai::types::ChatCompletionRequestToolMessageArgs::default()
                            .tool_call_id(tool_call.id)
                            .content(result)
                            .build()?,
                    ));
                }
                iterations += 1;
            } else {
                return Ok(choice
                    .message
                    .content
                    .unwrap_or_else(|| existing_content.to_string()));
            }
        }

        // Request final output
        messages.push(
            ChatCompletionRequestUserMessageArgs::default()
                .content("Please provide the final enhanced documentation now in markdown format.")
                .build()?
                .into(),
        );

        let final_request = CreateChatCompletionRequestArgs::default()
            .model(&self.config.model)
            .messages(messages)
            .build()?;

        let final_response = self.client.chat().create(final_request).await?;

        Ok(final_response
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .unwrap_or_else(|| existing_content.to_string()))
    }

    fn build_section_prompt(&self, structure: &CodebaseStructure, plan: &SectionPlan) -> String {
        let structure_summary = CodebaseAnalyzer::summarize_structure(structure);

        let section_guidance = match plan.section_type {
            SectionType::Overview => {
                "Write a project overview that includes:\n\
                 - What the project does (high-level purpose)\n\
                 - Key features and capabilities\n\
                 - Use cases and target audience\n\
                 Search for README, lib.rs docstrings, and project metadata."
            }
            SectionType::GettingStarted => {
                "Write a getting started guide that includes:\n\
                 - Installation instructions\n\
                 - Basic configuration\n\
                 - Quick start example\n\
                 - Common first steps\n\
                 Search for examples/, CLI help, and README quick start sections."
            }
            SectionType::Architecture => {
                "Write an architecture overview that includes:\n\
                 - Module structure and organization\n\
                 - Data flow and key interactions\n\
                 - Design patterns used\n\
                 - Key abstractions and their purposes\n\
                 Search for mod.rs files, public exports, and module docstrings."
            }
            SectionType::ApiReference => {
                "Write API reference documentation that includes:\n\
                 - Public modules and their purposes\n\
                 - Key structs, enums, and traits\n\
                 - Important functions and their signatures\n\
                 - Usage examples for each major component\n\
                 Search for pub fn, pub struct, pub trait declarations."
            }
            SectionType::Examples => {
                "Write an examples guide that includes:\n\
                 - Runnable code examples\n\
                 - Common use case demonstrations\n\
                 - Step-by-step tutorials\n\
                 Search for examples/ directory and test files for inspiration."
            }
            SectionType::Contributing => {
                "Write a contributing guide that includes:\n\
                 - Development setup\n\
                 - Code style and conventions\n\
                 - Testing guidelines\n\
                 - Pull request process\n\
                 Search for CONTRIBUTING.md, Makefile, and CI configuration."
            }
            SectionType::Custom(_) => {
                "Write documentation for this custom section based on its description."
            }
        };

        format!(
            "## Task\nWrite the \"{}\" section for the project documentation.\n\n\
             ## Section Description\n{}\n\n\
             ## Guidelines\n{}\n\n\
             ## Codebase Structure\n{}\n\n\
             Use the search_code and get_file tools to gather information, then write comprehensive documentation in markdown format.",
            plan.title,
            plan.description,
            section_guidance,
            structure_summary
        )
    }

    async fn handle_tool_call(&mut self, name: &str, args: &Value) -> Result<String> {
        match name {
            "search_code" => {
                let query = args
                    .get("query")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(5) as usize;

                self.progress.searching(query);

                let results = self
                    .search_engine
                    .search(&self.index_name, query, limit)
                    .await?;

                let mut output = String::new();
                for (i, result) in results.iter().enumerate() {
                    output.push_str(&format!(
                        "Result {}: {} (lines {}-{})\n```\n{}\n```\n\n",
                        i + 1,
                        result.file_path,
                        result.start_line,
                        result.end_line,
                        result.content
                    ));
                }

                if output.is_empty() {
                    output = "No results found.".to_string();
                }

                Ok(output)
            }
            "get_file" => {
                let path = args
                    .get("path")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();

                self.progress.verbose(&format!("Reading file: {}", path));

                match self.search_engine.get_file(path, None, None).await {
                    Ok(file_content) => Ok(format!("File: {}\n\n{}", path, file_content.content)),
                    Err(e) => Ok(format!("Error reading file: {}", e)),
                }
            }
            _ => Ok("Unknown tool".to_string()),
        }
    }

    // =========================================================================
    // Section-Specific Generators (Tasks 6.1-6.5)
    // =========================================================================

    /// Generate overview section - project description, features, use cases
    pub async fn generate_overview(&mut self, structure: &CodebaseStructure) -> Result<String> {
        let plan = SectionPlan {
            section_type: SectionType::Overview,
            title: "Overview".to_string(),
            path: "overview.md".to_string(),
            action: SectionAction::Generate,
            description: "High-level project description, features, and use cases".to_string(),
        };

        let mut pre_gathered_context = String::new();

        // Search for README content
        let readme_results = self
            .search_engine
            .search(
                &self.index_name,
                "README project description overview features",
                3,
            )
            .await?;

        if !readme_results.is_empty() {
            pre_gathered_context.push_str("## README Content\n");
            for result in &readme_results {
                pre_gathered_context.push_str(&format!(
                    "From {}:\n{}\n\n",
                    result.file_path, result.content
                ));
            }
        }

        // Search for lib.rs or main entry point docs
        let lib_results = self
            .search_engine
            .search(
                &self.index_name,
                "//! crate documentation lib.rs main module",
                2,
            )
            .await?;

        if !lib_results.is_empty() {
            pre_gathered_context.push_str("## Crate Documentation\n");
            for result in &lib_results {
                pre_gathered_context.push_str(&format!(
                    "From {}:\n{}\n\n",
                    result.file_path, result.content
                ));
            }
        }

        self.generate_section_with_context(structure, &plan, &pre_gathered_context)
            .await
    }

    /// Generate getting started section - installation, quick start, basic usage
    pub async fn generate_getting_started(
        &mut self,
        structure: &CodebaseStructure,
    ) -> Result<String> {
        let plan = SectionPlan {
            section_type: SectionType::GettingStarted,
            title: "Getting Started".to_string(),
            path: "getting-started.md".to_string(),
            action: SectionAction::Generate,
            description: "Installation, configuration, and quick start guide".to_string(),
        };

        let mut pre_gathered_context = String::new();

        // Search for examples
        let example_results = self
            .search_engine
            .search(&self.index_name, "example basic usage fn main simple", 5)
            .await?;

        if !example_results.is_empty() {
            pre_gathered_context.push_str("## Example Code\n");
            for result in &example_results {
                pre_gathered_context.push_str(&format!(
                    "From {}:\n```\n{}\n```\n\n",
                    result.file_path, result.content
                ));
            }
        }

        // Search for CLI or configuration
        let config_results = self
            .search_engine
            .search(
                &self.index_name,
                "CLI args config configuration setup init",
                3,
            )
            .await?;

        if !config_results.is_empty() {
            pre_gathered_context.push_str("## Configuration\n");
            for result in &config_results {
                pre_gathered_context.push_str(&format!(
                    "From {}:\n{}\n\n",
                    result.file_path, result.content
                ));
            }
        }

        self.generate_section_with_context(structure, &plan, &pre_gathered_context)
            .await
    }

    /// Generate architecture section - module structure, design patterns
    pub async fn generate_architecture(&mut self, structure: &CodebaseStructure) -> Result<String> {
        let plan = SectionPlan {
            section_type: SectionType::Architecture,
            title: "Architecture".to_string(),
            path: "architecture.md".to_string(),
            action: SectionAction::Generate,
            description: "Module structure, data flow, and design patterns".to_string(),
        };

        let mut pre_gathered_context = String::new();

        // Use the codebase structure summary
        pre_gathered_context.push_str("## Module Structure\n");
        pre_gathered_context.push_str(&CodebaseAnalyzer::summarize_structure(structure));
        pre_gathered_context.push('\n');

        // Search for mod.rs files to understand module organization
        let mod_results = self
            .search_engine
            .search(&self.index_name, "mod.rs //! module pub mod submodule", 10)
            .await?;

        if !mod_results.is_empty() {
            pre_gathered_context.push_str("\n## Module Declarations\n");
            for result in &mod_results {
                pre_gathered_context.push_str(&format!(
                    "From {}:\n{}\n\n",
                    result.file_path, result.content
                ));
            }
        }

        self.generate_section_with_context(structure, &plan, &pre_gathered_context)
            .await
    }

    /// Generate API reference section - per-module documentation
    pub async fn generate_api_reference(
        &mut self,
        structure: &CodebaseStructure,
    ) -> Result<String> {
        let plan = SectionPlan {
            section_type: SectionType::ApiReference,
            title: "API Reference".to_string(),
            path: "api-reference.md".to_string(),
            action: SectionAction::Generate,
            description: "Public API documentation organized by module".to_string(),
        };

        let mut pre_gathered_context = String::new();

        // Search for public items
        let pub_results = self
            .search_engine
            .search(
                &self.index_name,
                "pub fn pub struct pub enum pub trait impl",
                15,
            )
            .await?;

        if !pub_results.is_empty() {
            pre_gathered_context.push_str("## Public API Items\n");
            for result in &pub_results {
                pre_gathered_context.push_str(&format!(
                    "### {}\n```rust\n{}\n```\n\n",
                    result.file_path, result.content
                ));
            }
        }

        self.generate_section_with_context(structure, &plan, &pre_gathered_context)
            .await
    }

    /// Generate examples section - extract and document usage examples
    pub async fn generate_examples(&mut self, structure: &CodebaseStructure) -> Result<String> {
        let plan = SectionPlan {
            section_type: SectionType::Examples,
            title: "Examples".to_string(),
            path: "examples.md".to_string(),
            action: SectionAction::Generate,
            description: "Usage examples and tutorials".to_string(),
        };

        let mut pre_gathered_context = String::new();

        // Search in examples directory
        let example_results = self
            .search_engine
            .search(
                &self.index_name,
                "examples/ fn main example demonstration",
                10,
            )
            .await?;

        if !example_results.is_empty() {
            pre_gathered_context.push_str("## Example Files\n");
            for result in &example_results {
                pre_gathered_context.push_str(&format!(
                    "### {}\n```rust\n{}\n```\n\n",
                    result.file_path, result.content
                ));
            }
        }

        // Search in tests for usage patterns
        let test_results = self
            .search_engine
            .search(&self.index_name, "#[test] fn test_ assert example", 5)
            .await?;

        if !test_results.is_empty() {
            pre_gathered_context.push_str("## Test Examples\n");
            for result in &test_results {
                pre_gathered_context.push_str(&format!(
                    "### {}\n```rust\n{}\n```\n\n",
                    result.file_path, result.content
                ));
            }
        }

        self.generate_section_with_context(structure, &plan, &pre_gathered_context)
            .await
    }

    /// Generate section with pre-gathered context to reduce tool-calling iterations
    async fn generate_section_with_context(
        &mut self,
        structure: &CodebaseStructure,
        plan: &SectionPlan,
        pre_gathered_context: &str,
    ) -> Result<String> {
        let base_prompt = self.build_section_prompt(structure, plan);

        let enhanced_prompt = if pre_gathered_context.is_empty() {
            base_prompt
        } else {
            format!(
                "{}\n\n## Pre-gathered Context\n{}\n\nUse this context along with additional searches if needed.",
                base_prompt, pre_gathered_context
            )
        };

        let mut messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(SECTION_SYSTEM_PROMPT)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(enhanced_prompt)
                .build()?
                .into(),
        ];

        let tools = vec![self.create_search_tool()?, self.create_get_file_tool()?];
        let mut iterations = 0;

        loop {
            if iterations >= self.config.max_iterations {
                break;
            }

            let request = CreateChatCompletionRequestArgs::default()
                .model(&self.config.model)
                .messages(messages.clone())
                .tools(tools.clone())
                .build()?;

            let response = self
                .client
                .chat()
                .create(request)
                .await
                .context("Failed to generate section")?;

            let choice = response
                .choices
                .into_iter()
                .next()
                .ok_or_else(|| anyhow::anyhow!("No response"))?;

            if let Some(tool_calls) = choice.message.tool_calls {
                for tool_call in tool_calls {
                    let args: Value =
                        serde_json::from_str(&tool_call.function.arguments).unwrap_or_default();

                    let result = self
                        .handle_tool_call(&tool_call.function.name, &args)
                        .await?;

                    messages.push(
                        ChatCompletionRequestAssistantMessageArgs::default()
                            .tool_calls(vec![tool_call.clone()])
                            .build()?
                            .into(),
                    );

                    messages.push(ChatCompletionRequestMessage::Tool(
                        async_openai::types::ChatCompletionRequestToolMessageArgs::default()
                            .tool_call_id(tool_call.id)
                            .content(result)
                            .build()?,
                    ));
                }
                iterations += 1;
            } else {
                return Ok(choice
                    .message
                    .content
                    .unwrap_or_else(|| format!("# {}\n\nDocumentation coming soon.", plan.title)));
            }
        }

        // Request final output after max iterations
        messages.push(
            ChatCompletionRequestUserMessageArgs::default()
                .content("Please provide the final documentation content now in markdown format.")
                .build()?
                .into(),
        );

        let final_request = CreateChatCompletionRequestArgs::default()
            .model(&self.config.model)
            .messages(messages)
            .build()?;

        let final_response = self.client.chat().create(final_request).await?;

        Ok(final_response
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .unwrap_or_else(|| format!("# {}\n\nDocumentation coming soon.", plan.title)))
    }

    fn create_search_tool(&self) -> Result<ChatCompletionTool> {
        let function = FunctionObjectArgs::default()
            .name("search_code")
            .description("Search the indexed codebase using semantic similarity.")
            .parameters(json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "The search query"
                    },
                    "limit": {
                        "type": "number",
                        "description": "Maximum results (default: 5)"
                    }
                },
                "required": ["query"]
            }))
            .build()?;

        Ok(ChatCompletionToolArgs::default()
            .r#type(ChatCompletionToolType::Function)
            .function(function)
            .build()?)
    }

    fn create_get_file_tool(&self) -> Result<ChatCompletionTool> {
        let function = FunctionObjectArgs::default()
            .name("get_file")
            .description("Get the full content of a file by path.")
            .parameters(json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "The file path to read"
                    }
                },
                "required": ["path"]
            }))
            .build()?;

        Ok(ChatCompletionToolArgs::default()
            .r#type(ChatCompletionToolType::Function)
            .function(function)
            .build()?)
    }
}

/// Extract JSON from a string that may contain markdown code blocks
fn extract_json(content: &str) -> Result<String> {
    // Try to find JSON in code blocks first
    if let Some(start) = content.find("```json") {
        let after_marker = &content[start + 7..];
        if let Some(end) = after_marker.find("```") {
            return Ok(after_marker[..end].trim().to_string());
        }
    }

    // Try plain code blocks
    if let Some(start) = content.find("```") {
        let after_marker = &content[start + 3..];
        // Skip the language identifier if present
        let json_start = after_marker.find('\n').unwrap_or(0);
        let after_newline = &after_marker[json_start..];
        if let Some(end) = after_newline.find("```") {
            return Ok(after_newline[..end].trim().to_string());
        }
    }

    // Try to find raw JSON object
    if let Some(start) = content.find('{') {
        if let Some(end) = content.rfind('}') {
            return Ok(content[start..=end].to_string());
        }
    }

    anyhow::bail!("No JSON found in response")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_section_type_parse() {
        assert_eq!(SectionType::parse("overview"), SectionType::Overview);
        assert_eq!(
            SectionType::parse("getting-started"),
            SectionType::GettingStarted
        );
        assert_eq!(SectionType::parse("api"), SectionType::ApiReference);
        assert!(matches!(
            SectionType::parse("custom-section"),
            SectionType::Custom(_)
        ));
    }

    #[test]
    fn test_extract_json() {
        let with_block = "Here's the plan:\n```json\n{\"sections\": []}\n```\nDone.";
        assert_eq!(extract_json(with_block).unwrap(), "{\"sections\": []}");

        let raw = "Response: {\"key\": \"value\"} end";
        assert_eq!(extract_json(raw).unwrap(), "{\"key\": \"value\"}");
    }

    #[test]
    fn test_section_type_filename() {
        assert_eq!(SectionType::Overview.filename(), "overview.md");
        assert_eq!(SectionType::GettingStarted.filename(), "getting-started.md");
        assert_eq!(SectionType::ApiReference.filename(), "api-reference.md");
    }
}
