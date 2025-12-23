//! Query analyzer for LLM-assisted query understanding
//!
//! Analyzes search queries to determine optimal content type filters,
//! expand search terms, and classify query intent.

use anyhow::Result;
use async_openai::{
    config::OpenAIConfig,
    types::{
        ChatCompletionRequestMessage, ChatCompletionRequestSystemMessageArgs,
        ChatCompletionRequestUserMessageArgs, CreateChatCompletionRequestArgs,
    },
    Client,
};
use serde::{Deserialize, Serialize};

use ctx_core::config::ChatConfig;

/// Result of query analysis
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryAnalysis {
    /// Recommended content types to search
    pub content_types: Vec<String>,
    /// Expanded search terms (related concepts)
    pub expanded_terms: Vec<String>,
    /// Detected query intent
    pub intent: QueryIntent,
    /// Reasoning for the analysis
    pub reasoning: String,
}

/// Query intent classification
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum QueryIntent {
    /// Looking for implementation code
    #[default]
    Implementation,
    /// Looking for usage examples or documentation
    Usage,
    /// Debugging or error investigation
    Debugging,
    /// Looking for tests
    Testing,
    /// Looking for configuration
    Configuration,
    /// General exploration
    Exploration,
}

impl QueryIntent {
    pub fn as_str(&self) -> &'static str {
        match self {
            QueryIntent::Implementation => "implementation",
            QueryIntent::Usage => "usage",
            QueryIntent::Debugging => "debugging",
            QueryIntent::Testing => "testing",
            QueryIntent::Configuration => "configuration",
            QueryIntent::Exploration => "exploration",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "implementation" => QueryIntent::Implementation,
            "usage" => QueryIntent::Usage,
            "debugging" => QueryIntent::Debugging,
            "testing" => QueryIntent::Testing,
            "configuration" => QueryIntent::Configuration,
            "exploration" => QueryIntent::Exploration,
            _ => QueryIntent::Implementation,
        }
    }
}

/// Analyzer for understanding query intent and optimizing search
pub struct QueryAnalyzer {
    client: Client<OpenAIConfig>,
    model: String,
}

impl QueryAnalyzer {
    /// Create a new QueryAnalyzer with the given chat configuration
    pub fn new(config: &ChatConfig) -> Result<Self> {
        let mut openai_config = OpenAIConfig::new();

        if let Some(ref api_base) = config.api_base {
            openai_config = openai_config.with_api_base(api_base);
        }

        if let Some(ref api_key) = config.api_key {
            openai_config = openai_config.with_api_key(api_key);
        }

        Ok(Self {
            client: Client::with_config(openai_config),
            model: config.model.clone(),
        })
    }

    /// Analyze a query to determine optimal search parameters
    pub async fn analyze(&self, query: &str) -> Result<QueryAnalysis> {
        let system_prompt = QUERY_ANALYSIS_SYSTEM_PROMPT;
        let user_prompt = format!(
            "Analyze this search query and respond with JSON:\n\nQuery: {}",
            query
        );

        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content(system_prompt)
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(user_prompt)
                .build()?
                .into(),
        ];

        let request = CreateChatCompletionRequestArgs::default()
            .model(&self.model)
            .messages(messages)
            .temperature(0.0)
            .build()?;

        let response = self.client.chat().create(request).await?;

        let content = response
            .choices
            .first()
            .and_then(|c| c.message.content.as_ref())
            .ok_or_else(|| anyhow::anyhow!("No response from LLM"))?;

        self.parse_analysis_response(content, query)
    }

    /// Parse the LLM response into QueryAnalysis
    fn parse_analysis_response(
        &self,
        content: &str,
        original_query: &str,
    ) -> Result<QueryAnalysis> {
        // Try to extract JSON from the response
        let json_str = extract_json(content);

        if let Ok(parsed) = serde_json::from_str::<QueryAnalysisResponse>(&json_str) {
            return Ok(QueryAnalysis {
                content_types: parsed.content_types,
                expanded_terms: parsed.expanded_terms.unwrap_or_default(),
                intent: QueryIntent::parse(&parsed.intent),
                reasoning: parsed.reasoning.unwrap_or_default(),
            });
        }

        // Fallback to heuristic analysis if JSON parsing fails
        tracing::warn!("Failed to parse LLM response, using heuristic fallback");
        Ok(super::strategy::detect_query_intent_heuristic(
            original_query,
        ))
    }
}

/// Internal response structure for JSON parsing
#[derive(Debug, Deserialize)]
struct QueryAnalysisResponse {
    content_types: Vec<String>,
    #[serde(default)]
    expanded_terms: Option<Vec<String>>,
    intent: String,
    #[serde(default)]
    reasoning: Option<String>,
}

/// Extract JSON from a response that may contain markdown code blocks
fn extract_json(content: &str) -> String {
    // Try to find JSON in code blocks
    if let Some(start) = content.find("```json") {
        if let Some(end) = content[start + 7..].find("```") {
            return content[start + 7..start + 7 + end].trim().to_string();
        }
    }

    // Try to find JSON in generic code blocks
    if let Some(start) = content.find("```") {
        if let Some(end) = content[start + 3..].find("```") {
            let inner = content[start + 3..start + 3 + end].trim();
            // Skip language identifier if present
            if let Some(newline_pos) = inner.find('\n') {
                let potential_json = inner[newline_pos + 1..].trim();
                if potential_json.starts_with('{') {
                    return potential_json.to_string();
                }
            }
        }
    }

    // Try to find raw JSON object
    if let Some(start) = content.find('{') {
        if let Some(end) = content.rfind('}') {
            return content[start..=end].to_string();
        }
    }

    content.to_string()
}

const QUERY_ANALYSIS_SYSTEM_PROMPT: &str = r#"You are a search query analyzer for a code search engine. Analyze the user's query and determine the best search parameters.

Available content types:
- code: Source code files (functions, classes, implementations)
- test: Test files and test code
- docs: Documentation, README files, comments
- config: Configuration files (TOML, YAML, JSON configs)
- generated: Auto-generated code (should usually be excluded)
- data: Data files, SQL schemas

Respond with JSON only:
{
  "content_types": ["code"],  // Which content types to search (1-3 types)
  "expanded_terms": ["term1", "term2"],  // Related search terms (0-5 terms)
  "intent": "implementation",  // One of: implementation, usage, debugging, testing, configuration, exploration
  "reasoning": "Brief explanation of why these choices"
}

Guidelines:
- For "how does X work" → implementation intent, search code
- For "how to use X" or "example of X" → usage intent, search code + docs
- For error messages or stack traces → debugging intent, search code
- For "test X" or "testing" → testing intent, search test + code
- For "configure X" or "setup" → configuration intent, search config + docs
- Exclude "generated" unless explicitly requested
- Expand terms with related concepts (e.g., "auth" → ["authentication", "login", "session"])"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_query_intent_parse() {
        assert_eq!(
            QueryIntent::parse("implementation"),
            QueryIntent::Implementation
        );
        assert_eq!(QueryIntent::parse("usage"), QueryIntent::Usage);
        assert_eq!(QueryIntent::parse("debugging"), QueryIntent::Debugging);
        assert_eq!(QueryIntent::parse("testing"), QueryIntent::Testing);
        assert_eq!(
            QueryIntent::parse("configuration"),
            QueryIntent::Configuration
        );
        assert_eq!(QueryIntent::parse("exploration"), QueryIntent::Exploration);
        assert_eq!(QueryIntent::parse("unknown"), QueryIntent::Implementation);
    }

    #[test]
    fn test_extract_json() {
        let with_code_block = r#"Here's the analysis:
```json
{"content_types": ["code"], "intent": "implementation"}
```"#;
        assert!(extract_json(with_code_block).contains("content_types"));

        let raw_json = r#"Some text {"content_types": ["code"]} more text"#;
        assert!(extract_json(raw_json).starts_with('{'));
    }
}
