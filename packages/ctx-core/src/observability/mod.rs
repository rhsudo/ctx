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

/// Health status for observability components
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObservabilityHealth {
    /// Overall health status
    pub healthy: bool,
    /// Tracing component status
    pub tracing: ComponentHealth,
    /// Metrics component status
    pub metrics: ComponentHealth,
    /// Logging component status
    pub logging: ComponentHealth,
}

/// Health status of a single component
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComponentHealth {
    /// Whether the component is enabled
    pub enabled: bool,
    /// Whether the component is healthy
    pub healthy: bool,
    /// Optional error message if unhealthy
    pub error: Option<String>,
    /// Additional status information
    #[serde(default)]
    pub details: std::collections::HashMap<String, serde_json::Value>,
}

impl Default for ComponentHealth {
    fn default() -> Self {
        Self {
            enabled: false,
            healthy: true, // Disabled components are considered healthy
            error: None,
            details: std::collections::HashMap::new(),
        }
    }
}

impl ObservabilityHealth {
    /// Create a health status when observability is disabled
    pub fn disabled() -> Self {
        Self {
            healthy: true,
            tracing: ComponentHealth::default(),
            metrics: ComponentHealth::default(),
            logging: ComponentHealth::default(),
        }
    }

    /// Check health of all enabled observability components
    #[cfg(feature = "observability")]
    pub fn check(config: &ObservabilityConfig) -> Self {
        let tracing = if config.tracing.enabled {
            let ctx = TracingContext::global();
            let mut details = std::collections::HashMap::new();
            details.insert("span_count".to_string(), ctx.span_count().into());
            details.insert("pending_count".to_string(), ctx.pending_count().into());
            details.insert("provider".to_string(), config.tracing.provider.clone().into());

            // Check if credentials are configured
            let has_public_key = config.tracing.public_key.is_some()
                || std::env::var("LANGFUSE_PUBLIC_KEY").is_ok();
            let has_secret_key = config.tracing.secret_key.is_some()
                || std::env::var("LANGFUSE_SECRET_KEY").is_ok();

            let (healthy, error) = if !has_public_key || !has_secret_key {
                (false, Some("Langfuse credentials not configured".to_string()))
            } else {
                (true, None)
            };

            ComponentHealth {
                enabled: true,
                healthy,
                error,
                details,
            }
        } else {
            ComponentHealth::default()
        };

        let metrics = if config.metrics.enabled {
            let mut details = std::collections::HashMap::new();
            details.insert("endpoint".to_string(), config.metrics.endpoint.clone().into());

            ComponentHealth {
                enabled: true,
                healthy: true,
                error: None,
                details,
            }
        } else {
            ComponentHealth::default()
        };

        let logging = if config.logging.loki_enabled {
            let mut details = std::collections::HashMap::new();
            details.insert("format".to_string(), config.logging.format.clone().into());
            if let Some(ref endpoint) = config.logging.loki_endpoint {
                details.insert("loki_endpoint".to_string(), endpoint.clone().into());
            }

            ComponentHealth {
                enabled: true,
                healthy: true,
                error: None,
                details,
            }
        } else {
            ComponentHealth::default()
        };

        let healthy = (!tracing.enabled || tracing.healthy)
            && (!metrics.enabled || metrics.healthy)
            && (!logging.enabled || logging.healthy);

        Self {
            healthy,
            tracing,
            metrics,
            logging,
        }
    }

    /// Check health when observability feature is disabled
    #[cfg(not(feature = "observability"))]
    pub fn check(_config: &ObservabilityConfig) -> Self {
        Self::disabled()
    }
}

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
