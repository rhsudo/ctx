//! Result synthesizer for LLM-assisted search result analysis
//!
//! Synthesizes search results into a coherent summary with key findings,
//! relationships, and suggested next steps.

use anyhow::Result;
use async_openai::{
    config::OpenAIConfig,
    types::{
        ChatCompletionRequestMessage, ChatCompletionRequestSystemMessageArgs,
        ChatCompletionRequestUserMessageArgs, CreateChatCompletionRequestArgs,
    },
    Client,
};
use ctx_core::observability::tracing::{SpanKind, TracingContext};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use std::io::{self, Write};

use ctx_core::config::ChatConfig;

use super::{QueryAnalysis, SearchResult};

/// Synthesized analysis of search results
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchSynthesis {
    /// High-level summary of what was found
    pub summary: String,
    /// Key findings with specific details
    pub key_findings: Vec<String>,
    /// How the results relate to each other
    pub relationships: Option<String>,
    /// Indices of the most relevant results (0-indexed into results array)
    pub most_relevant: Vec<usize>,
    /// Suggested follow-up searches
    pub suggested_searches: Vec<String>,
}

/// Synthesizer for analyzing and summarizing search results
pub struct ResultSynthesizer {
    client: Client<OpenAIConfig>,
    model: String,
}

impl ResultSynthesizer {
    /// Create a new ResultSynthesizer with the given chat configuration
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

    /// Synthesize search results into a coherent analysis
    pub async fn synthesize(
        &self,
        query: &str,
        query_analysis: Option<&QueryAnalysis>,
        results: &[SearchResult],
    ) -> Result<SearchSynthesis> {
        // Start tracing span for LLM synthesis
        let tracing_ctx = TracingContext::global();
        let span = tracing_ctx.start_trace("synthesize", SpanKind::Llm);
        span.set_attribute("query", query);
        span.set_attribute("result_count", results.len() as i64);
        span.set_attribute("model", self.model.clone());

        if results.is_empty() {
            span.set_attribute("early_return", "empty_results");
            span.end_ok();
            return Ok(SearchSynthesis {
                summary: "No results found for this query.".to_string(),
                key_findings: vec![],
                relationships: None,
                most_relevant: vec![],
                suggested_searches: vec![],
            });
        }

        let system_prompt = SYNTHESIS_SYSTEM_PROMPT;
        let user_prompt = self.build_synthesis_prompt(query, query_analysis, results);

        // Track prompt length for token estimation
        let prompt_chars = system_prompt.len() + user_prompt.len();
        span.set_attribute("prompt_chars", prompt_chars as i64);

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
            .temperature(0.1)
            .build()?;

        let response = match self.client.chat().create(request).await {
            Ok(r) => r,
            Err(e) => {
                span.end_error(&e.to_string());
                return Err(e.into());
            }
        };

        // Track usage if available
        if let Some(usage) = &response.usage {
            span.set_attribute("prompt_tokens", usage.prompt_tokens as i64);
            span.set_attribute("completion_tokens", usage.completion_tokens as i64);
            span.set_attribute("total_tokens", usage.total_tokens as i64);
        }

        let content = response
            .choices
            .first()
            .and_then(|c| c.message.content.as_ref())
            .ok_or_else(|| {
                span.record_error("No response from LLM");
                anyhow::anyhow!("No response from LLM")
            })?;

        span.set_attribute("response_chars", content.len() as i64);
        span.end_ok();

        self.parse_synthesis_response(content, results.len(), content)
    }

    /// Synthesize search results and stream the response directly to stdout
    pub async fn synthesize_streaming(
        &self,
        query: &str,
        query_analysis: Option<&QueryAnalysis>,
        results: &[SearchResult],
    ) -> Result<()> {
        // Start tracing span for streaming LLM synthesis
        let tracing_ctx = TracingContext::global();
        let span = tracing_ctx.start_trace("synthesize_streaming", SpanKind::Llm);
        span.set_attribute("query", query);
        span.set_attribute("result_count", results.len() as i64);
        span.set_attribute("model", self.model.clone());
        span.set_attribute("streaming", true);

        if results.is_empty() {
            println!("No results found for this query.");
            span.set_attribute("early_return", "empty_results");
            span.end_ok();
            return Ok(());
        }

        let system_prompt = STREAMING_SYNTHESIS_PROMPT;
        let user_prompt = self.build_synthesis_prompt(query, query_analysis, results);

        // Track prompt length for token estimation
        let prompt_chars = system_prompt.len() + user_prompt.len();
        span.set_attribute("prompt_chars", prompt_chars as i64);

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
            .temperature(0.3)
            .stream(true)
            .build()?;

        let mut stream = match self.client.chat().create_stream(request).await {
            Ok(s) => s,
            Err(e) => {
                span.end_error(&e.to_string());
                return Err(e.into());
            }
        };

        let mut total_chars = 0;
        let mut chunk_count = 0;

        while let Some(response) = stream.next().await {
            match response {
                Ok(resp) => {
                    if let Some(choice) = resp.choices.first() {
                        if let Some(ref content) = choice.delta.content {
                            print!("{}", content);
                            io::stdout().flush()?;
                            total_chars += content.len();
                            chunk_count += 1;
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("Stream error: {}", e);
                    span.record_error(&e.to_string());
                }
            }
        }
        println!();

        span.set_attribute("response_chars", total_chars as i64);
        span.set_attribute("chunk_count", chunk_count as i64);
        span.end_ok();

        Ok(())
    }

    /// Build the prompt for synthesis
    fn build_synthesis_prompt(
        &self,
        query: &str,
        query_analysis: Option<&QueryAnalysis>,
        results: &[SearchResult],
    ) -> String {
        let mut prompt = format!("Query: {}\n\n", query);

        if let Some(analysis) = query_analysis {
            prompt.push_str(&format!(
                "Query Intent: {:?}\nContent Types Searched: {:?}\n\n",
                analysis.intent, analysis.content_types
            ));
        }

        prompt.push_str("Search Results:\n\n");

        for (idx, result) in results.iter().enumerate() {
            prompt.push_str(&format!("--- Result {} ---\n", idx));
            prompt.push_str(&format!(
                "File: {} (lines {}-{})\n",
                result.file_path, result.start_line, result.end_line
            ));

            if let Some(ref lang) = result.language {
                prompt.push_str(&format!("Language: {}\n", lang));
            }

            if let Some(ref content_type) = result.content_type {
                prompt.push_str(&format!("Content Type: {}\n", content_type));
            }

            if let Some(ref scope) = result.symbol_scope {
                let scope_kind = result.scope_kind.as_deref().unwrap_or("scope");
                prompt.push_str(&format!("Within {}: {}\n", scope_kind, scope));
            }

            prompt.push_str(&format!("Score: {:.3}\n", result.score));
            prompt.push_str(&format!("Content:\n```\n{}\n```\n\n", result.content));
        }

        prompt
    }

    /// Parse the LLM response into SearchSynthesis
    fn parse_synthesis_response(
        &self,
        content: &str,
        result_count: usize,
        raw_response: &str,
    ) -> Result<SearchSynthesis> {
        let json_str = extract_json(content);

        match serde_json::from_str::<SynthesisResponse>(&json_str) {
            Ok(parsed) => {
                // Validate and clamp most_relevant indices
                let most_relevant: Vec<usize> = parsed
                    .most_relevant
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|&idx| idx < result_count)
                    .collect();

                Ok(SearchSynthesis {
                    summary: parsed.summary,
                    key_findings: parsed.key_findings.unwrap_or_default(),
                    relationships: parsed.relationships,
                    most_relevant,
                    suggested_searches: parsed.suggested_searches.unwrap_or_default(),
                })
            }
            Err(e) => {
                // Log the parse error for debugging
                tracing::debug!(
                    "Failed to parse synthesis JSON: {}. Extracted: {}",
                    e,
                    &json_str[..json_str.len().min(200)]
                );

                // Fallback: use the raw LLM response as the summary
                Ok(SearchSynthesis {
                    summary: raw_response.to_string(),
                    key_findings: vec![],
                    relationships: None,
                    most_relevant: if result_count > 0 { vec![0] } else { vec![] },
                    suggested_searches: vec![],
                })
            }
        }
    }
}

/// Internal response structure for JSON parsing
#[derive(Debug, Deserialize)]
struct SynthesisResponse {
    summary: String,
    #[serde(default)]
    key_findings: Option<Vec<String>>,
    #[serde(default)]
    relationships: Option<String>,
    #[serde(default)]
    most_relevant: Option<Vec<usize>>,
    #[serde(default)]
    suggested_searches: Option<Vec<String>>,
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

const SYNTHESIS_SYSTEM_PROMPT: &str = r#"You are a code search result analyzer. Synthesize the search results into actionable insights.

Respond with JSON only:
{
  "summary": "Concise 1-2 sentence summary of what was found and its relevance to the query",
  "key_findings": [
    "Specific finding 1 with file and line reference",
    "Specific finding 2 with details"
  ],
  "relationships": "How the results relate to each other (call chains, dependencies, etc.) or null if not applicable",
  "most_relevant": [0, 2],  // 0-indexed array of the most relevant result indices
  "suggested_searches": ["follow-up search 1", "related concept to explore"]
}

Guidelines:
- Be specific and information-dense in findings
- Reference file paths and line numbers
- Identify entry points, main implementations, and helpers
- Note any patterns (e.g., "all results are in the auth module")
- Suggest searches for related code the user might need
- most_relevant should contain 1-3 indices of the best results"#;

const STREAMING_SYNTHESIS_PROMPT: &str = r#"You are a code search result analyzer. Synthesize the search results into a clear, human-readable summary.

Write a concise analysis that includes:
1. A brief summary of what was found and how it relates to the query
2. Key findings with specific file paths and line numbers
3. How the code pieces relate to each other (call chains, dependencies, patterns)
4. Suggestions for follow-up exploration if relevant

Be direct, specific, and information-dense. Reference actual file paths and line numbers from the results.
Format your response for terminal output - use plain text, no markdown headers or special formatting."#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_json() {
        let with_code_block = r#"Here's the synthesis:
```json
{"summary": "Found auth code", "key_findings": ["Login in auth.rs"]}
```"#;
        let extracted = extract_json(with_code_block);
        assert!(extracted.contains("summary"));

        let raw_json = r#"{"summary": "Found code"}"#;
        assert_eq!(extract_json(raw_json), raw_json);
    }

    #[test]
    fn test_empty_results_synthesis() {
        let synthesis = SearchSynthesis {
            summary: "No results found".to_string(),
            key_findings: vec![],
            relationships: None,
            most_relevant: vec![],
            suggested_searches: vec![],
        };
        assert!(synthesis.key_findings.is_empty());
    }

    #[test]
    fn test_extract_json_from_generic_code_block() {
        let content = r#"Here is the result:
```
{"summary": "Test", "key_findings": ["Finding 1"]}
```"#;
        let extracted = extract_json(content);
        assert!(extracted.contains("summary"));
        assert!(extracted.contains("key_findings"));
    }

    #[test]
    fn test_extract_json_raw_object() {
        let content = r#"Some text before {"summary": "Test"} and after"#;
        let extracted = extract_json(content);
        assert_eq!(extracted, r#"{"summary": "Test"}"#);
    }

    #[test]
    fn test_synthesis_response_parsing() {
        let json = r#"{
            "summary": "Found authentication code",
            "key_findings": ["JWT validation in auth.rs", "Password hashing in crypto.rs"],
            "relationships": "Auth module calls crypto utilities",
            "most_relevant": [0, 2],
            "suggested_searches": ["session management"]
        }"#;

        let parsed: SynthesisResponse = serde_json::from_str(json).expect("Should parse");
        assert_eq!(parsed.summary, "Found authentication code");
        assert_eq!(parsed.key_findings.unwrap().len(), 2);
        assert_eq!(parsed.most_relevant.unwrap(), vec![0, 2]);
    }

    #[test]
    fn test_synthesis_response_minimal() {
        let json = r#"{"summary": "Minimal response"}"#;
        let parsed: SynthesisResponse = serde_json::from_str(json).expect("Should parse");
        assert_eq!(parsed.summary, "Minimal response");
        assert!(parsed.key_findings.is_none());
        assert!(parsed.relationships.is_none());
    }

    #[test]
    fn test_search_synthesis_serialization() {
        let synthesis = SearchSynthesis {
            summary: "Test summary".to_string(),
            key_findings: vec!["Finding 1".to_string(), "Finding 2".to_string()],
            relationships: Some("A calls B".to_string()),
            most_relevant: vec![0, 1],
            suggested_searches: vec!["follow up".to_string()],
        };

        let json = serde_json::to_string(&synthesis).expect("Should serialize");
        let deserialized: SearchSynthesis =
            serde_json::from_str(&json).expect("Should deserialize");

        assert_eq!(deserialized.summary, synthesis.summary);
        assert_eq!(deserialized.key_findings.len(), 2);
        assert_eq!(deserialized.most_relevant, vec![0, 1]);
    }
}
