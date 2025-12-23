//! RAGAS-style evaluation metrics for RAG quality assessment
//!
//! Provides metrics for:
//! - Context relevance: Are retrieved chunks relevant to the question?
//! - Faithfulness: Is the answer grounded in the context?
//! - Answer relevance: Does the answer address the question?

use anyhow::{Context, Result};
use async_openai::{
    config::OpenAIConfig,
    types::{
        ChatCompletionRequestMessage, ChatCompletionRequestSystemMessageArgs,
        ChatCompletionRequestUserMessageArgs, CreateChatCompletionRequestArgs,
    },
    Client,
};
use ctx_core::observability::tracing::{SpanKind, TracingContext};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use ctx_core::config::ChatConfig;

/// A single evaluation sample with question, ground truth, and optional context
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalSample {
    /// The question to evaluate
    pub question: String,
    /// The ground truth answer (for reference)
    #[serde(default)]
    pub ground_truth: Option<String>,
    /// Retrieved context chunks
    #[serde(default)]
    pub context: Vec<String>,
    /// Generated answer
    #[serde(default)]
    pub answer: Option<String>,
}

/// Evaluation metrics for a single sample
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalMetrics {
    /// Context relevance score (0-1): How relevant is the context to the question?
    pub context_relevance: f64,
    /// Faithfulness score (0-1): Is the answer grounded in the context?
    pub faithfulness: f64,
    /// Answer relevance score (0-1): Does the answer address the question?
    pub answer_relevance: f64,
    /// Overall score (average of all metrics)
    pub overall: f64,
}

impl EvalMetrics {
    /// Calculate overall score as average of all metrics
    pub fn calculate_overall(&mut self) {
        self.overall = (self.context_relevance + self.faithfulness + self.answer_relevance) / 3.0;
    }
}

/// Result of evaluating a single sample
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalResult {
    /// The evaluated sample
    pub sample: EvalSample,
    /// Calculated metrics
    pub metrics: EvalMetrics,
    /// Detailed feedback
    pub feedback: String,
}

/// A set of evaluation samples for batch processing
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalSet {
    /// Name of the evaluation set
    pub name: String,
    /// Description
    #[serde(default)]
    pub description: Option<String>,
    /// Evaluation samples
    pub samples: Vec<EvalSample>,
}

impl EvalSet {
    /// Load an evaluation set from a JSON file
    pub fn load(path: &std::path::Path) -> Result<Self> {
        let content = std::fs::read_to_string(path)?;
        let set: EvalSet = serde_json::from_str(&content)?;
        Ok(set)
    }

    /// Save the evaluation set to a JSON file
    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        let content = serde_json::to_string_pretty(self)?;
        std::fs::write(path, content)?;
        Ok(())
    }

    /// Create a new empty evaluation set
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            description: None,
            samples: Vec::new(),
        }
    }

    /// Add a sample to the evaluation set
    pub fn add_sample(&mut self, sample: EvalSample) {
        self.samples.push(sample);
    }
}

const CONTEXT_RELEVANCE_PROMPT: &str = r#"You are evaluating the relevance of retrieved context to a question.

Rate how relevant the context is to answering the question on a scale of 0-10, where:
- 0: Completely irrelevant
- 5: Partially relevant
- 10: Highly relevant

Question: {question}

Context:
{context}

Respond with only a number from 0-10."#;

const FAITHFULNESS_PROMPT: &str = r#"You are evaluating whether an answer is grounded in the provided context.

Rate how faithful the answer is to the context on a scale of 0-10, where:
- 0: Contains claims not supported by context
- 5: Partially supported
- 10: Fully supported by context

Context:
{context}

Answer: {answer}

Respond with only a number from 0-10."#;

const ANSWER_RELEVANCE_PROMPT: &str = r#"You are evaluating whether an answer addresses the question.

Rate how well the answer addresses the question on a scale of 0-10, where:
- 0: Does not address the question
- 5: Partially addresses the question
- 10: Fully and correctly addresses the question

Question: {question}

Answer: {answer}

Respond with only a number from 0-10."#;

/// RAGAS-style evaluator for RAG quality assessment
pub struct RagasEvaluator {
    client: Client<OpenAIConfig>,
    model: String,
}

impl RagasEvaluator {
    /// Create a new RAGAS evaluator
    pub fn new(chat_config: &ChatConfig) -> Result<Self> {
        let mut openai_config = OpenAIConfig::default();

        if let Some(ref api_base) = chat_config.api_base {
            openai_config = openai_config.with_api_base(api_base);
        }

        if let Some(ref api_key) = chat_config.api_key {
            openai_config = openai_config.with_api_key(api_key);
        }

        let http_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()?;

        let client = Client::with_config(openai_config).with_http_client(http_client);

        Ok(Self {
            client,
            model: chat_config.model.clone(),
        })
    }

    /// Evaluate a single sample
    pub async fn evaluate(&self, sample: &EvalSample) -> Result<EvalResult> {
        // Start tracing span for RAGAS evaluation
        let tracing_ctx = TracingContext::global();
        let span = tracing_ctx.start_trace("ragas_evaluate", SpanKind::Llm);
        span.set_attribute("question_length", sample.question.len() as i64);
        span.set_attribute("context_chunks", sample.context.len() as i64);
        span.set_attribute("has_answer", sample.answer.is_some());
        span.set_attribute("model", self.model.clone());

        let context_str = sample.context.join("\n\n---\n\n");
        let answer = sample.answer.as_deref().unwrap_or("No answer provided");

        // Evaluate context relevance
        let context_relevance_span =
            tracing_ctx.start_trace("ragas_context_relevance", SpanKind::Llm);
        let context_relevance = match self
            .score_metric(
                &CONTEXT_RELEVANCE_PROMPT
                    .replace("{question}", &sample.question)
                    .replace("{context}", &context_str),
            )
            .await
        {
            Ok(score) => {
                context_relevance_span.set_attribute("score", score);
                context_relevance_span.end_ok();
                score
            }
            Err(e) => {
                context_relevance_span.end_error(&e.to_string());
                span.record_error("context_relevance failed");
                return Err(e);
            }
        };

        // Evaluate faithfulness
        let faithfulness_span = tracing_ctx.start_trace("ragas_faithfulness", SpanKind::Llm);
        let faithfulness = match self
            .score_metric(
                &FAITHFULNESS_PROMPT
                    .replace("{context}", &context_str)
                    .replace("{answer}", answer),
            )
            .await
        {
            Ok(score) => {
                faithfulness_span.set_attribute("score", score);
                faithfulness_span.end_ok();
                score
            }
            Err(e) => {
                faithfulness_span.end_error(&e.to_string());
                span.record_error("faithfulness failed");
                return Err(e);
            }
        };

        // Evaluate answer relevance
        let answer_relevance_span =
            tracing_ctx.start_trace("ragas_answer_relevance", SpanKind::Llm);
        let answer_relevance = match self
            .score_metric(
                &ANSWER_RELEVANCE_PROMPT
                    .replace("{question}", &sample.question)
                    .replace("{answer}", answer),
            )
            .await
        {
            Ok(score) => {
                answer_relevance_span.set_attribute("score", score);
                answer_relevance_span.end_ok();
                score
            }
            Err(e) => {
                answer_relevance_span.end_error(&e.to_string());
                span.record_error("answer_relevance failed");
                return Err(e);
            }
        };

        let mut metrics = EvalMetrics {
            context_relevance,
            faithfulness,
            answer_relevance,
            overall: 0.0,
        };
        metrics.calculate_overall();

        // Record final metrics on parent span
        span.set_attribute("context_relevance", context_relevance);
        span.set_attribute("faithfulness", faithfulness);
        span.set_attribute("answer_relevance", answer_relevance);
        span.set_attribute("overall", metrics.overall);
        span.end_ok();

        let feedback = format!(
            "Context relevance: {:.1}/10, Faithfulness: {:.1}/10, Answer relevance: {:.1}/10",
            context_relevance * 10.0,
            faithfulness * 10.0,
            answer_relevance * 10.0
        );

        Ok(EvalResult {
            sample: sample.clone(),
            metrics,
            feedback,
        })
    }

    /// Evaluate a batch of samples
    pub async fn evaluate_batch(&self, samples: &[EvalSample]) -> Result<Vec<EvalResult>> {
        let mut results = Vec::new();
        for sample in samples {
            let result = self.evaluate(sample).await?;
            results.push(result);
        }
        Ok(results)
    }

    /// Evaluate an entire evaluation set
    pub async fn evaluate_set(&self, eval_set: &EvalSet) -> Result<(Vec<EvalResult>, EvalMetrics)> {
        let results = self.evaluate_batch(&eval_set.samples).await?;

        // Calculate aggregate metrics
        let n = results.len() as f64;
        let aggregate = EvalMetrics {
            context_relevance: results
                .iter()
                .map(|r| r.metrics.context_relevance)
                .sum::<f64>()
                / n,
            faithfulness: results.iter().map(|r| r.metrics.faithfulness).sum::<f64>() / n,
            answer_relevance: results
                .iter()
                .map(|r| r.metrics.answer_relevance)
                .sum::<f64>()
                / n,
            overall: results.iter().map(|r| r.metrics.overall).sum::<f64>() / n,
        };

        Ok((results, aggregate))
    }

    /// Score a single metric using LLM
    async fn score_metric(&self, prompt: &str) -> Result<f64> {
        let messages: Vec<ChatCompletionRequestMessage> = vec![
            ChatCompletionRequestSystemMessageArgs::default()
                .content("You are an evaluation assistant. Respond only with a number.")
                .build()?
                .into(),
            ChatCompletionRequestUserMessageArgs::default()
                .content(prompt)
                .build()?
                .into(),
        ];

        let request = CreateChatCompletionRequestArgs::default()
            .model(&self.model)
            .messages(messages)
            .max_tokens(10u32)
            .build()?;

        let response = self
            .client
            .chat()
            .create(request)
            .await
            .context("Failed to get evaluation score")?;

        let content = response
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .unwrap_or_default();

        // Parse the score (0-10) and normalize to 0-1
        let raw_score: f64 = content.trim().parse().unwrap_or(5.0);
        let clamped = raw_score.clamp(0.0, 10.0);
        let score = clamped / 10.0;

        Ok(score)
    }

    /// Export results in RAGAS-compatible JSON format
    pub fn export_ragas_json(results: &[EvalResult]) -> Result<String> {
        let export: Vec<serde_json::Value> = results
            .iter()
            .map(|r| {
                serde_json::json!({
                    "question": r.sample.question,
                    "contexts": r.sample.context,
                    "answer": r.sample.answer,
                    "ground_truth": r.sample.ground_truth,
                    "context_relevance": r.metrics.context_relevance,
                    "faithfulness": r.metrics.faithfulness,
                    "answer_relevance": r.metrics.answer_relevance,
                    "overall": r.metrics.overall
                })
            })
            .collect();

        Ok(serde_json::to_string_pretty(&export)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_eval_set_serialization() {
        let mut set = EvalSet::new("test");
        set.add_sample(EvalSample {
            question: "How does authentication work?".to_string(),
            ground_truth: Some("Using JWT tokens".to_string()),
            context: vec!["auth.rs: implements JWT".to_string()],
            answer: Some("Authentication uses JWT tokens".to_string()),
        });

        let json = serde_json::to_string(&set).unwrap();
        let parsed: EvalSet = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.samples.len(), 1);
    }
}
