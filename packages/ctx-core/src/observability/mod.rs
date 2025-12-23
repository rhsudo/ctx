//! Observability infrastructure for ctx
//!
//! This module provides tracing, metrics, and logging capabilities for
//! monitoring and debugging ctx operations. All observability features
//! are optional and can be disabled via configuration.
//!
//! # Features
//!
//! - **Tracing**: Distributed tracing with Langfuse integration
//! - **Metrics**: Prometheus-compatible metrics for monitoring
//! - **Logging**: Structured logging with trace correlation
//!
//! # Configuration
//!
//! ```toml
//! [observability]
//! enabled = true
//!
//! [observability.tracing]
//! enabled = true
//! provider = "langfuse"
//! endpoint = "https://cloud.langfuse.com"
//! sample_rate = 1.0
//!
//! [observability.metrics]
//! enabled = true
//! endpoint = "0.0.0.0:9090"
//! ```

#[cfg(feature = "observability")]
pub mod logging;

#[cfg(feature = "observability")]
pub mod metrics;

#[cfg(feature = "observability")]
pub mod tracing;

// Re-export key types for convenience
#[cfg(feature = "observability")]
pub use logging::{LogEntry, LoggingConfig, LokiShipper};

#[cfg(feature = "observability")]
pub use metrics::{Metrics, MetricsConfig};

#[cfg(feature = "observability")]
pub use tracing::{Span, SpanKind, TracingConfig, TracingContext};

use serde::{Deserialize, Serialize};

/// Top-level observability configuration
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ObservabilityConfig {
    /// Enable observability features globally
    #[serde(default)]
    pub enabled: bool,

    /// Tracing configuration
    #[cfg(feature = "observability")]
    #[serde(default)]
    pub tracing: TracingConfig,

    /// Metrics configuration
    #[cfg(feature = "observability")]
    #[serde(default)]
    pub metrics: MetricsConfig,

    /// Logging configuration
    #[cfg(feature = "observability")]
    #[serde(default)]
    pub logging: LoggingConfig,

    /// Logging configuration (stub when feature disabled)
    #[cfg(not(feature = "observability"))]
    #[serde(default)]
    pub logging: BasicLoggingConfig,
}

/// Basic logging configuration (available without observability feature)
#[cfg(not(feature = "observability"))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BasicLoggingConfig {
    /// Log format: "json", "pretty", or "compact"
    #[serde(default = "default_log_format")]
    pub format: String,
}

#[cfg(not(feature = "observability"))]
impl Default for BasicLoggingConfig {
    fn default() -> Self {
        Self {
            format: "pretty".to_string(),
        }
    }
}

#[cfg(not(feature = "observability"))]
fn default_log_format() -> String {
    "pretty".to_string()
}
