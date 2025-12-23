//! Distributed tracing infrastructure for ctx
//!
//! This module provides distributed tracing capabilities with Langfuse integration
//! for monitoring and debugging operations across the indexing, search, and MCP
//! pipelines.
//!
//! # Architecture
//!
//! ```text
//! Operation → TracingContext → Span → Langfuse Client → Langfuse API
//! ```
//!
//! # Usage
//!
//! ```rust,ignore
//! use ctx_core::observability::tracing::{TracingContext, SpanKind};
//!
//! // Create a tracing context
//! let ctx = TracingContext::new(&config).await?;
//!
//! // Start a span for an operation
//! let span = ctx.start_span("search_code", SpanKind::Search);
//! span.set_attribute("query", "find auth");
//! span.set_attribute("collection", "my_project");
//!
//! // ... perform operation ...
//!
//! // End the span (automatically records duration)
//! span.end_ok();
//! ```

use anyhow::Result;
use chrono::{DateTime, Utc};
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Instant;
use uuid::Uuid;

/// Global tracing context singleton
static GLOBAL_CONTEXT: OnceCell<Arc<TracingContext>> = OnceCell::new();

/// Tracing configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TracingConfig {
    /// Enable tracing
    #[serde(default)]
    pub enabled: bool,

    /// Tracing provider: "langfuse" (default) or "noop" for testing
    #[serde(default = "default_provider")]
    pub provider: String,

    /// Langfuse API endpoint
    #[serde(default = "default_endpoint")]
    pub endpoint: String,

    /// Langfuse public key (or env: LANGFUSE_PUBLIC_KEY)
    #[serde(default)]
    pub public_key: Option<String>,

    /// Langfuse secret key (or env: LANGFUSE_SECRET_KEY)
    #[serde(default)]
    pub secret_key: Option<String>,

    /// Sample rate (0.0-1.0) for high-volume operations
    #[serde(default = "default_sample_rate")]
    pub sample_rate: f64,

    /// Batch size for uploading spans
    #[serde(default = "default_batch_size")]
    pub batch_size: usize,

    /// Flush interval in milliseconds
    #[serde(default = "default_flush_interval_ms")]
    pub flush_interval_ms: u64,
}

impl Default for TracingConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: default_provider(),
            endpoint: default_endpoint(),
            public_key: None,
            secret_key: None,
            sample_rate: default_sample_rate(),
            batch_size: default_batch_size(),
            flush_interval_ms: default_flush_interval_ms(),
        }
    }
}

fn default_provider() -> String {
    "langfuse".to_string()
}

fn default_endpoint() -> String {
    "https://cloud.langfuse.com".to_string()
}

fn default_sample_rate() -> f64 {
    1.0
}

fn default_batch_size() -> usize {
    100
}

fn default_flush_interval_ms() -> u64 {
    5000
}

/// Kind of span/operation being traced
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpanKind {
    /// Indexing operation
    Indexing,
    /// Search operation
    Search,
    /// MCP tool call
    McpTool,
    /// Embedding generation
    Embedding,
    /// LLM completion
    Llm,
    /// File processing
    FileProcess,
    /// Evaluation run
    Eval,
    /// Generic operation
    Generic,
}

impl SpanKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            SpanKind::Indexing => "indexing",
            SpanKind::Search => "search",
            SpanKind::McpTool => "mcp_tool",
            SpanKind::Embedding => "embedding",
            SpanKind::Llm => "llm",
            SpanKind::FileProcess => "file_process",
            SpanKind::Eval => "eval",
            SpanKind::Generic => "generic",
        }
    }
}

/// Status of a completed span
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpanStatus {
    Ok,
    Error,
    Cancelled,
}

/// A span representing a unit of work being traced
pub struct Span {
    /// Unique span ID
    id: String,

    /// Parent trace ID
    trace_id: String,

    /// Parent span ID (if nested)
    parent_span_id: Option<String>,

    /// Span name/operation
    name: String,

    /// Kind of span
    kind: SpanKind,

    /// Start time
    start_time: Instant,

    /// Start timestamp (for reporting)
    start_timestamp: DateTime<Utc>,

    /// Attributes/metadata
    attributes: RwLock<HashMap<String, serde_json::Value>>,

    /// Reference to tracing context for reporting
    context: Arc<TracingContext>,

    /// Whether this span was sampled
    sampled: bool,
}

impl Span {
    /// Set a string attribute on the span
    pub fn set_attribute(&self, key: &str, value: impl Into<serde_json::Value>) {
        if self.sampled {
            if let Ok(mut attrs) = self.attributes.write() {
                attrs.insert(key.to_string(), value.into());
            }
        }
    }

    /// Set multiple attributes at once
    pub fn set_attributes(&self, attrs: impl IntoIterator<Item = (String, serde_json::Value)>) {
        if self.sampled {
            if let Ok(mut existing) = self.attributes.write() {
                for (k, v) in attrs {
                    existing.insert(k, v);
                }
            }
        }
    }

    /// Record an error on the span
    pub fn record_error(&self, error: &str) {
        self.set_attribute("error", true);
        self.set_attribute("error.message", error);
    }

    /// End the span with success status
    pub fn end_ok(self) {
        self.end_with_status(SpanStatus::Ok);
    }

    /// End the span with error status
    pub fn end_error(self, error: &str) {
        self.record_error(error);
        self.end_with_status(SpanStatus::Error);
    }

    /// End the span with a specific status
    pub fn end_with_status(self, status: SpanStatus) {
        if !self.sampled {
            return;
        }

        let duration_ms = self.start_time.elapsed().as_millis() as f64;
        let end_timestamp = Utc::now();

        let completed = CompletedSpan {
            id: self.id.clone(),
            trace_id: self.trace_id.clone(),
            parent_span_id: self.parent_span_id.clone(),
            name: self.name.clone(),
            kind: self.kind,
            start_timestamp: self.start_timestamp,
            end_timestamp,
            duration_ms,
            status,
            attributes: self.attributes.read().map(|a| a.clone()).unwrap_or_default(),
        };

        self.context.record_span(completed);
    }

    /// Get the span ID
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Get the trace ID
    pub fn trace_id(&self) -> &str {
        &self.trace_id
    }

    /// Create a child span
    pub fn child(&self, name: &str, kind: SpanKind) -> Span {
        self.context
            .start_span_with_parent(name, kind, &self.trace_id, Some(&self.id))
    }
}

/// A completed span ready for reporting
#[derive(Debug, Clone, Serialize)]
pub struct CompletedSpan {
    pub id: String,
    pub trace_id: String,
    pub parent_span_id: Option<String>,
    pub name: String,
    pub kind: SpanKind,
    pub start_timestamp: DateTime<Utc>,
    pub end_timestamp: DateTime<Utc>,
    pub duration_ms: f64,
    pub status: SpanStatus,
    pub attributes: HashMap<String, serde_json::Value>,
}

/// Tracing context for managing traces and spans
pub struct TracingContext {
    config: TracingConfig,
    pending_spans: RwLock<Vec<CompletedSpan>>,
    span_count: AtomicU64,
    http_client: Option<reqwest::Client>,
}

impl TracingContext {
    /// Create a new tracing context
    pub fn new(config: &TracingConfig) -> Result<Self> {
        let http_client = if config.enabled && config.provider == "langfuse" {
            Some(reqwest::Client::new())
        } else {
            None
        };

        Ok(Self {
            config: config.clone(),
            pending_spans: RwLock::new(Vec::new()),
            span_count: AtomicU64::new(0),
            http_client,
        })
    }

    /// Initialize the global tracing context
    pub fn init_global(config: &TracingConfig) -> Result<()> {
        let ctx = Arc::new(Self::new(config)?);
        GLOBAL_CONTEXT
            .set(ctx)
            .map_err(|_| anyhow::anyhow!("Global tracing context already initialized"))?;
        Ok(())
    }

    /// Get the global tracing context (returns a no-op context if not initialized)
    pub fn global() -> Arc<TracingContext> {
        GLOBAL_CONTEXT
            .get()
            .cloned()
            .unwrap_or_else(|| Arc::new(Self::noop()))
    }

    /// Create a no-op tracing context (for when tracing is disabled)
    pub fn noop() -> Self {
        Self {
            config: TracingConfig::default(),
            pending_spans: RwLock::new(Vec::new()),
            span_count: AtomicU64::new(0),
            http_client: None,
        }
    }

    /// Check if tracing is enabled
    pub fn is_enabled(&self) -> bool {
        self.config.enabled
    }

    /// Start a new trace with a root span
    pub fn start_trace(self: &Arc<Self>, name: &str, kind: SpanKind) -> Span {
        let trace_id = Uuid::new_v4().to_string();
        self.start_span_with_parent(name, kind, &trace_id, None)
    }

    /// Start a span within an existing trace
    pub fn start_span(self: &Arc<Self>, name: &str, kind: SpanKind) -> Span {
        // Start a new trace if no parent context
        self.start_trace(name, kind)
    }

    /// Start a span with explicit parent information
    fn start_span_with_parent(
        self: &Arc<Self>,
        name: &str,
        kind: SpanKind,
        trace_id: &str,
        parent_span_id: Option<&str>,
    ) -> Span {
        let sampled = self.should_sample();

        Span {
            id: Uuid::new_v4().to_string(),
            trace_id: trace_id.to_string(),
            parent_span_id: parent_span_id.map(|s| s.to_string()),
            name: name.to_string(),
            kind,
            start_time: Instant::now(),
            start_timestamp: Utc::now(),
            attributes: RwLock::new(HashMap::new()),
            context: Arc::clone(self),
            sampled,
        }
    }

    /// Determine if this operation should be sampled
    fn should_sample(&self) -> bool {
        if !self.config.enabled {
            return false;
        }

        if self.config.sample_rate >= 1.0 {
            return true;
        }

        if self.config.sample_rate <= 0.0 {
            return false;
        }

        rand::random::<f64>() < self.config.sample_rate
    }

    /// Record a completed span
    fn record_span(&self, span: CompletedSpan) {
        self.span_count.fetch_add(1, Ordering::Relaxed);

        if let Ok(mut pending) = self.pending_spans.write() {
            pending.push(span);

            // Auto-flush if batch size exceeded
            if pending.len() >= self.config.batch_size {
                let spans_to_flush: Vec<_> = pending.drain(..).collect();
                drop(pending); // Release lock before async operation

                // Spawn background flush task
                if self.http_client.is_some() {
                    let ctx = self.clone_for_flush();
                    tokio::spawn(async move {
                        if let Err(e) = ctx.flush_spans(spans_to_flush).await {
                            tracing::debug!("Failed to flush spans: {}", e);
                        }
                    });
                }
            }
        }
    }

    /// Clone essential data for flush operation (avoid cloning the whole context)
    fn clone_for_flush(&self) -> FlushContext {
        FlushContext {
            endpoint: self.config.endpoint.clone(),
            public_key: self.config.public_key.clone(),
            secret_key: self.config.secret_key.clone(),
            http_client: self.http_client.clone(),
        }
    }

    /// Flush all pending spans to the tracing backend
    pub async fn flush(&self) -> Result<()> {
        let spans_to_flush: Vec<_> = {
            let mut pending = self
                .pending_spans
                .write()
                .map_err(|e| anyhow::anyhow!("Lock poisoned: {}", e))?;
            pending.drain(..).collect()
        };

        if spans_to_flush.is_empty() {
            return Ok(());
        }

        self.clone_for_flush().flush_spans(spans_to_flush).await
    }

    /// Get the total number of spans recorded
    pub fn span_count(&self) -> u64 {
        self.span_count.load(Ordering::Relaxed)
    }

    /// Get the number of pending spans
    pub fn pending_count(&self) -> usize {
        self.pending_spans.read().map(|p| p.len()).unwrap_or(0)
    }
}

/// Helper struct for flush operations
struct FlushContext {
    endpoint: String,
    public_key: Option<String>,
    secret_key: Option<String>,
    http_client: Option<reqwest::Client>,
}

impl FlushContext {
    async fn flush_spans(&self, spans: Vec<CompletedSpan>) -> Result<()> {
        let client = match &self.http_client {
            Some(c) => c,
            None => return Ok(()), // No-op if client not available
        };

        let public_key = self
            .public_key
            .clone()
            .or_else(|| std::env::var("LANGFUSE_PUBLIC_KEY").ok())
            .ok_or_else(|| anyhow::anyhow!("Langfuse public key not configured"))?;

        let secret_key = self
            .secret_key
            .clone()
            .or_else(|| std::env::var("LANGFUSE_SECRET_KEY").ok())
            .ok_or_else(|| anyhow::anyhow!("Langfuse secret key not configured"))?;

        // Convert spans to Langfuse ingestion format
        let batch = LangfuseBatch::from_spans(spans);

        let url = format!("{}/api/public/ingestion", self.endpoint);

        let response = client
            .post(&url)
            .basic_auth(&public_key, Some(&secret_key))
            .json(&batch)
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            tracing::debug!("Langfuse ingestion failed: {} - {}", status, body);
        }

        Ok(())
    }
}

/// Langfuse batch ingestion format
#[derive(Debug, Serialize)]
struct LangfuseBatch {
    batch: Vec<LangfuseEvent>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type")]
enum LangfuseEvent {
    #[serde(rename = "span-create")]
    SpanCreate(LangfuseSpan),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LangfuseSpan {
    id: String,
    trace_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_observation_id: Option<String>,
    name: String,
    start_time: DateTime<Utc>,
    end_time: DateTime<Utc>,
    metadata: HashMap<String, serde_json::Value>,
    level: String,
    status_message: Option<String>,
}

impl LangfuseBatch {
    fn from_spans(spans: Vec<CompletedSpan>) -> Self {
        let batch = spans
            .into_iter()
            .map(|span| {
                let mut metadata = span.attributes;
                metadata.insert("kind".to_string(), span.kind.as_str().into());
                metadata.insert("duration_ms".to_string(), span.duration_ms.into());

                let (level, status_message) = match span.status {
                    SpanStatus::Ok => ("DEFAULT".to_string(), None),
                    SpanStatus::Error => (
                        "ERROR".to_string(),
                        metadata
                            .get("error.message")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string()),
                    ),
                    SpanStatus::Cancelled => ("WARNING".to_string(), Some("Cancelled".to_string())),
                };

                LangfuseEvent::SpanCreate(LangfuseSpan {
                    id: span.id,
                    trace_id: span.trace_id,
                    parent_observation_id: span.parent_span_id,
                    name: span.name,
                    start_time: span.start_timestamp,
                    end_time: span.end_timestamp,
                    metadata,
                    level,
                    status_message,
                })
            })
            .collect();

        Self { batch }
    }
}

/// Convenience trait for tracing operations
pub trait Traceable {
    /// Execute an operation with tracing
    fn traced<F, T>(
        &self,
        ctx: &Arc<TracingContext>,
        name: &str,
        kind: SpanKind,
        f: F,
    ) -> Result<T>
    where
        F: FnOnce(&Span) -> Result<T>;
}

/// RAII guard for automatic span completion
pub struct SpanGuard {
    span: Option<Span>,
    error: Option<String>,
}

impl SpanGuard {
    /// Create a new span guard
    pub fn new(span: Span) -> Self {
        Self {
            span: Some(span),
            error: None,
        }
    }

    /// Mark the span as failed with an error
    pub fn set_error(&mut self, error: impl Into<String>) {
        self.error = Some(error.into());
    }

    /// Get a reference to the underlying span
    pub fn span(&self) -> Option<&Span> {
        self.span.as_ref()
    }
}

impl Drop for SpanGuard {
    fn drop(&mut self) {
        if let Some(span) = self.span.take() {
            if let Some(error) = self.error.take() {
                span.end_error(&error);
            } else {
                span.end_ok();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_span_creation() {
        let config = TracingConfig {
            enabled: true,
            sample_rate: 1.0,
            ..Default::default()
        };

        let ctx = Arc::new(TracingContext::new(&config).unwrap());
        let span = ctx.start_trace("test_op", SpanKind::Generic);

        assert!(!span.id().is_empty());
        assert!(!span.trace_id().is_empty());

        span.set_attribute("key", "value");
        span.end_ok();

        assert_eq!(ctx.span_count(), 1);
    }

    #[test]
    fn test_child_spans() {
        let config = TracingConfig {
            enabled: true,
            sample_rate: 1.0,
            ..Default::default()
        };

        let ctx = Arc::new(TracingContext::new(&config).unwrap());
        let parent = ctx.start_trace("parent", SpanKind::Search);
        let parent_trace_id = parent.trace_id().to_string();

        let child = parent.child("child", SpanKind::Embedding);
        assert_eq!(child.trace_id(), parent_trace_id);

        child.end_ok();
        parent.end_ok();

        assert_eq!(ctx.span_count(), 2);
    }

    #[test]
    fn test_disabled_tracing() {
        let config = TracingConfig {
            enabled: false,
            ..Default::default()
        };

        let ctx = Arc::new(TracingContext::new(&config).unwrap());
        let span = ctx.start_trace("test_op", SpanKind::Generic);

        span.set_attribute("key", "value");
        span.end_ok();

        // Spans should not be recorded when disabled
        assert_eq!(ctx.span_count(), 0);
    }

    #[test]
    fn test_noop_context() {
        let ctx = TracingContext::noop();
        assert!(!ctx.is_enabled());
    }

    #[test]
    fn test_span_guard() {
        let config = TracingConfig {
            enabled: true,
            sample_rate: 1.0,
            ..Default::default()
        };

        let ctx = Arc::new(TracingContext::new(&config).unwrap());

        {
            let span = ctx.start_trace("guarded", SpanKind::Generic);
            let _guard = SpanGuard::new(span);
            // Guard will auto-close span on drop
        }

        assert_eq!(ctx.span_count(), 1);
    }
}
