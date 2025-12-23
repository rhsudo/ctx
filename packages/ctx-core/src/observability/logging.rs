//! Structured logging infrastructure for ctx
//!
//! This module provides structured JSON logging with Loki integration
//! for centralized log aggregation and querying.
//!
//! # Features
//!
//! - JSON formatted logs with structured fields
//! - Trace ID injection for correlation with distributed tracing
//! - Loki streaming for log aggregation
//! - Sensitive data redaction
//!
//! # Usage
//!
//! ```rust,ignore
//! use ctx_core::observability::logging::{init_logging, LoggingConfig};
//!
//! let config = LoggingConfig {
//!     format: "json".to_string(),
//!     loki_enabled: true,
//!     loki_endpoint: Some("http://localhost:3100".to_string()),
//!     ..Default::default()
//! };
//!
//! init_logging(&config)?;
//! ```

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// Logging configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggingConfig {
    /// Log format: "json", "pretty", or "compact"
    #[serde(default = "default_format")]
    pub format: String,

    /// Enable Loki integration
    #[serde(default)]
    pub loki_enabled: bool,

    /// Loki endpoint URL
    #[serde(default)]
    pub loki_endpoint: Option<String>,

    /// Static labels for Loki (service, environment, etc.)
    #[serde(default)]
    pub loki_labels: HashMap<String, String>,

    /// Enable sensitive data redaction
    #[serde(default = "default_true")]
    pub redact_sensitive: bool,

    /// Patterns to redact (regex patterns)
    #[serde(default = "default_redaction_patterns")]
    pub redaction_patterns: Vec<String>,

    /// Batch size for Loki uploads
    #[serde(default = "default_batch_size")]
    pub batch_size: usize,

    /// Flush interval in milliseconds
    #[serde(default = "default_flush_interval_ms")]
    pub flush_interval_ms: u64,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            format: default_format(),
            loki_enabled: false,
            loki_endpoint: None,
            loki_labels: HashMap::new(),
            redact_sensitive: true,
            redaction_patterns: default_redaction_patterns(),
            batch_size: default_batch_size(),
            flush_interval_ms: default_flush_interval_ms(),
        }
    }
}

fn default_format() -> String {
    "pretty".to_string()
}

fn default_true() -> bool {
    true
}

fn default_redaction_patterns() -> Vec<String> {
    vec![
        // API keys
        r#"(?i)(api[_-]?key|apikey|secret|token|password|auth)[=:\s]+['"]?[\w\-\.]+['"]?"#.to_string(),
        // Bearer tokens
        r"(?i)bearer\s+[\w\-\.]+".to_string(),
        // Basic auth
        r"(?i)basic\s+[\w\+/=]+".to_string(),
    ]
}

fn default_batch_size() -> usize {
    100
}

fn default_flush_interval_ms() -> u64 {
    1000
}

/// A structured log entry
#[derive(Debug, Clone, Serialize)]
pub struct LogEntry {
    /// Timestamp in RFC3339 format
    pub timestamp: String,

    /// Log level
    pub level: String,

    /// Log message
    pub message: String,

    /// Trace ID for correlation
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace_id: Option<String>,

    /// Span ID
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span_id: Option<String>,

    /// Target/module path
    pub target: String,

    /// Additional structured fields
    #[serde(flatten)]
    pub fields: HashMap<String, serde_json::Value>,
}

/// Loki push request format
#[derive(Debug, Serialize)]
struct LokiPushRequest {
    streams: Vec<LokiStream>,
}

#[derive(Debug, Serialize)]
struct LokiStream {
    stream: HashMap<String, String>,
    values: Vec<(String, String)>,
}

/// Loki log shipper
pub struct LokiShipper {
    config: LoggingConfig,
    client: reqwest::Client,
    buffer: Arc<RwLock<Vec<LogEntry>>>,
}

impl LokiShipper {
    /// Create a new Loki shipper
    pub fn new(config: &LoggingConfig) -> Self {
        Self {
            config: config.clone(),
            client: reqwest::Client::new(),
            buffer: Arc::new(RwLock::new(Vec::new())),
        }
    }

    /// Add a log entry to the buffer
    pub async fn push(&self, entry: LogEntry) {
        let mut buffer = self.buffer.write().await;
        buffer.push(entry);

        if buffer.len() >= self.config.batch_size {
            let entries: Vec<_> = buffer.drain(..).collect();
            drop(buffer);
            self.flush_entries(entries).await;
        }
    }

    /// Flush all buffered entries
    pub async fn flush(&self) {
        let entries: Vec<_> = {
            let mut buffer = self.buffer.write().await;
            buffer.drain(..).collect()
        };

        if !entries.is_empty() {
            self.flush_entries(entries).await;
        }
    }

    async fn flush_entries(&self, entries: Vec<LogEntry>) {
        let endpoint = match &self.config.loki_endpoint {
            Some(e) => e,
            None => return,
        };

        // Build Loki stream labels
        let mut labels = self.config.loki_labels.clone();
        labels.insert("job".to_string(), "ctx".to_string());

        // Convert entries to Loki format
        let values: Vec<(String, String)> = entries
            .into_iter()
            .map(|e| {
                let ts = chrono::DateTime::parse_from_rfc3339(&e.timestamp)
                    .map(|dt| dt.timestamp_nanos_opt().unwrap_or(0).to_string())
                    .unwrap_or_else(|_| chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0).to_string());
                let log_line = serde_json::to_string(&e).unwrap_or_else(|_| e.message.clone());
                (ts, log_line)
            })
            .collect();

        let request = LokiPushRequest {
            streams: vec![LokiStream {
                stream: labels,
                values,
            }],
        };

        let url = format!("{}/loki/api/v1/push", endpoint);
        if let Err(e) = self.client.post(&url).json(&request).send().await {
            tracing::debug!("Failed to push logs to Loki: {}", e);
        }
    }
}

/// Redact sensitive data from a string
pub fn redact_sensitive(text: &str, patterns: &[String]) -> String {
    let mut result = text.to_string();

    for pattern in patterns {
        if let Ok(re) = regex::Regex::new(pattern) {
            result = re.replace_all(&result, "[REDACTED]").to_string();
        }
    }

    result
}

/// Format a log entry as JSON
pub fn format_json(entry: &LogEntry) -> String {
    serde_json::to_string(entry).unwrap_or_else(|_| format!("{:?}", entry))
}

/// Format a log entry as pretty-printed output
pub fn format_pretty(entry: &LogEntry) -> String {
    let level_color = match entry.level.as_str() {
        "ERROR" => "\x1b[31m", // Red
        "WARN" => "\x1b[33m",  // Yellow
        "INFO" => "\x1b[32m",  // Green
        "DEBUG" => "\x1b[34m", // Blue
        "TRACE" => "\x1b[35m", // Magenta
        _ => "\x1b[0m",        // Reset
    };

    let reset = "\x1b[0m";
    let dim = "\x1b[2m";

    let trace_info = entry
        .trace_id
        .as_ref()
        .map(|t| format!(" [trace:{}]", &t[..8.min(t.len())]))
        .unwrap_or_default();

    format!(
        "{}{}{} {}{}{}{} {}",
        dim, entry.timestamp, reset, level_color, entry.level, reset, trace_info, entry.message
    )
}

/// Format a log entry as compact output (single line, no colors)
pub fn format_compact(entry: &LogEntry) -> String {
    let trace_info = entry
        .trace_id
        .as_ref()
        .map(|t| format!(" trace={}", t))
        .unwrap_or_default();

    format!(
        "{} {} [{}]{} {}",
        entry.timestamp, entry.level, entry.target, trace_info, entry.message
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_redact_sensitive() {
        let patterns = default_redaction_patterns();

        let text = "Authorization: Bearer sk-abc123xyz";
        let redacted = redact_sensitive(text, &patterns);
        assert!(redacted.contains("[REDACTED]"));
        assert!(!redacted.contains("sk-abc123xyz"));

        let text2 = "api_key=secret123";
        let redacted2 = redact_sensitive(text2, &patterns);
        assert!(redacted2.contains("[REDACTED]"));
    }

    #[test]
    fn test_format_json() {
        let entry = LogEntry {
            timestamp: "2024-01-01T00:00:00Z".to_string(),
            level: "INFO".to_string(),
            message: "Test message".to_string(),
            trace_id: Some("abc123".to_string()),
            span_id: None,
            target: "test::module".to_string(),
            fields: HashMap::new(),
        };

        let json = format_json(&entry);
        assert!(json.contains("Test message"));
        assert!(json.contains("abc123"));
    }

    #[test]
    fn test_format_pretty() {
        let entry = LogEntry {
            timestamp: "2024-01-01T00:00:00Z".to_string(),
            level: "INFO".to_string(),
            message: "Test message".to_string(),
            trace_id: Some("abc123".to_string()),
            span_id: None,
            target: "test::module".to_string(),
            fields: HashMap::new(),
        };

        let pretty = format_pretty(&entry);
        assert!(pretty.contains("Test message"));
        assert!(pretty.contains("trace:abc123"));
    }

    #[test]
    fn test_format_compact() {
        let entry = LogEntry {
            timestamp: "2024-01-01T00:00:00Z".to_string(),
            level: "ERROR".to_string(),
            message: "Error occurred".to_string(),
            trace_id: None,
            span_id: None,
            target: "test::module".to_string(),
            fields: HashMap::new(),
        };

        let compact = format_compact(&entry);
        assert!(compact.contains("Error occurred"));
        assert!(compact.contains("[test::module]"));
    }

    #[test]
    fn test_logging_config_defaults() {
        let config = LoggingConfig::default();
        assert_eq!(config.format, "pretty");
        assert!(!config.loki_enabled);
        assert!(config.redact_sensitive);
    }
}
