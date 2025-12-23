//! Prometheus metrics infrastructure for ctx
//!
//! This module provides Prometheus-compatible metrics collection for monitoring
//! ctx operations including indexing, search, and MCP tool calls.
//!
//! # Metrics
//!
//! ## Counters
//! - `ctx_indexing_files_total` - Total files indexed (by status)
//! - `ctx_search_requests_total` - Total search requests (by collection, intent)
//! - `ctx_mcp_tool_calls_total` - Total MCP tool calls (by tool, status)
//! - `ctx_embedding_requests_total` - Total embedding requests
//!
//! ## Histograms
//! - `ctx_indexing_duration_seconds` - Time to index files
//! - `ctx_search_latency_seconds` - Search request latency
//! - `ctx_mcp_tool_latency_seconds` - MCP tool execution time
//! - `ctx_embedding_latency_seconds` - Embedding generation time
//!
//! ## Gauges
//! - `ctx_active_sessions` - Number of active search sessions
//! - `ctx_collection_size_bytes` - Size of indexed collections
//! - `ctx_vector_count` - Number of vectors in collections
//!
//! # Usage
//!
//! ```rust,ignore
//! use ctx_core::observability::metrics::Metrics;
//!
//! // Initialize metrics
//! Metrics::init(&config)?;
//!
//! // Record metrics
//! Metrics::global().record_search("my_collection", "code_search", 0.150);
//! Metrics::global().increment_mcp_calls("search_code", "success");
//! ```

use once_cell::sync::OnceCell;
use prometheus::{
    Counter, CounterVec, Encoder, Gauge, GaugeVec, Histogram, HistogramOpts, HistogramVec, Opts,
    Registry, TextEncoder,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Global metrics instance
static GLOBAL_METRICS: OnceCell<Arc<Metrics>> = OnceCell::new();

/// Metrics configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricsConfig {
    /// Enable metrics collection
    #[serde(default)]
    pub enabled: bool,

    /// Metrics endpoint address (for Prometheus scraping)
    #[serde(default = "default_endpoint")]
    pub endpoint: String,

    /// Namespace prefix for all metrics
    #[serde(default = "default_namespace")]
    pub namespace: String,
}

impl Default for MetricsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            endpoint: default_endpoint(),
            namespace: default_namespace(),
        }
    }
}

fn default_endpoint() -> String {
    "0.0.0.0:9090".to_string()
}

fn default_namespace() -> String {
    "ctx".to_string()
}

/// Metrics collector for ctx operations
pub struct Metrics {
    config: MetricsConfig,
    registry: Registry,

    // Counters
    indexing_files_total: CounterVec,
    search_requests_total: CounterVec,
    mcp_tool_calls_total: CounterVec,
    embedding_requests_total: Counter,
    errors_total: CounterVec,

    // Histograms
    indexing_duration_seconds: HistogramVec,
    search_latency_seconds: HistogramVec,
    mcp_tool_latency_seconds: HistogramVec,
    embedding_latency_seconds: Histogram,

    // Gauges
    active_sessions: Gauge,
    collection_size_bytes: GaugeVec,
    vector_count: GaugeVec,
}

impl Metrics {
    /// Create a new metrics collector
    pub fn new(config: &MetricsConfig) -> anyhow::Result<Self> {
        let registry = Registry::new();
        let namespace = &config.namespace;

        // Counters
        let indexing_files_total = CounterVec::new(
            Opts::new("indexing_files_total", "Total number of files indexed")
                .namespace(namespace),
            &["status", "file_type"],
        )?;

        let search_requests_total = CounterVec::new(
            Opts::new("search_requests_total", "Total number of search requests")
                .namespace(namespace),
            &["collection", "search_type", "status"],
        )?;

        let mcp_tool_calls_total = CounterVec::new(
            Opts::new("mcp_tool_calls_total", "Total number of MCP tool calls").namespace(namespace),
            &["tool_name", "status"],
        )?;

        let embedding_requests_total = Counter::with_opts(
            Opts::new(
                "embedding_requests_total",
                "Total number of embedding requests",
            )
            .namespace(namespace),
        )?;

        let errors_total = CounterVec::new(
            Opts::new("errors_total", "Total number of errors by type").namespace(namespace),
            &["error_type", "component"],
        )?;

        // Histograms with appropriate buckets
        let indexing_buckets = vec![0.01, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0];
        let indexing_duration_seconds = HistogramVec::new(
            HistogramOpts::new(
                "indexing_duration_seconds",
                "Time spent indexing files in seconds",
            )
            .namespace(namespace)
            .buckets(indexing_buckets),
            &["pipeline", "file_type"],
        )?;

        let search_buckets = vec![
            0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0,
        ];
        let search_latency_seconds = HistogramVec::new(
            HistogramOpts::new("search_latency_seconds", "Search request latency in seconds")
                .namespace(namespace)
                .buckets(search_buckets.clone()),
            &["collection", "search_type"],
        )?;

        let mcp_tool_latency_seconds = HistogramVec::new(
            HistogramOpts::new(
                "mcp_tool_latency_seconds",
                "MCP tool execution time in seconds",
            )
            .namespace(namespace)
            .buckets(search_buckets.clone()),
            &["tool_name"],
        )?;

        let embedding_latency_seconds = Histogram::with_opts(
            HistogramOpts::new(
                "embedding_latency_seconds",
                "Embedding generation time in seconds",
            )
            .namespace(namespace)
            .buckets(search_buckets),
        )?;

        // Gauges
        let active_sessions =
            Gauge::with_opts(Opts::new("active_sessions", "Number of active sessions").namespace(namespace))?;

        let collection_size_bytes = GaugeVec::new(
            Opts::new("collection_size_bytes", "Size of indexed collections in bytes")
                .namespace(namespace),
            &["collection"],
        )?;

        let vector_count = GaugeVec::new(
            Opts::new("vector_count", "Number of vectors in collections").namespace(namespace),
            &["collection"],
        )?;

        // Register all metrics
        registry.register(Box::new(indexing_files_total.clone()))?;
        registry.register(Box::new(search_requests_total.clone()))?;
        registry.register(Box::new(mcp_tool_calls_total.clone()))?;
        registry.register(Box::new(embedding_requests_total.clone()))?;
        registry.register(Box::new(errors_total.clone()))?;
        registry.register(Box::new(indexing_duration_seconds.clone()))?;
        registry.register(Box::new(search_latency_seconds.clone()))?;
        registry.register(Box::new(mcp_tool_latency_seconds.clone()))?;
        registry.register(Box::new(embedding_latency_seconds.clone()))?;
        registry.register(Box::new(active_sessions.clone()))?;
        registry.register(Box::new(collection_size_bytes.clone()))?;
        registry.register(Box::new(vector_count.clone()))?;

        Ok(Self {
            config: config.clone(),
            registry,
            indexing_files_total,
            search_requests_total,
            mcp_tool_calls_total,
            embedding_requests_total,
            errors_total,
            indexing_duration_seconds,
            search_latency_seconds,
            mcp_tool_latency_seconds,
            embedding_latency_seconds,
            active_sessions,
            collection_size_bytes,
            vector_count,
        })
    }

    /// Create a no-op metrics collector
    pub fn noop() -> Self {
        Self::new(&MetricsConfig::default()).expect("Failed to create noop metrics")
    }

    /// Initialize the global metrics collector
    pub fn init_global(config: &MetricsConfig) -> anyhow::Result<()> {
        let metrics = Arc::new(Self::new(config)?);
        GLOBAL_METRICS
            .set(metrics)
            .map_err(|_| anyhow::anyhow!("Global metrics already initialized"))?;
        Ok(())
    }

    /// Get the global metrics collector (returns a no-op collector if not initialized)
    pub fn global() -> Arc<Metrics> {
        GLOBAL_METRICS
            .get()
            .cloned()
            .unwrap_or_else(|| Arc::new(Self::noop()))
    }

    /// Check if metrics are enabled
    pub fn is_enabled(&self) -> bool {
        self.config.enabled
    }

    // === Indexing Metrics ===

    /// Record a file indexing operation
    pub fn record_indexing(&self, status: &str, file_type: &str, duration_secs: f64) {
        if !self.config.enabled {
            return;
        }

        self.indexing_files_total
            .with_label_values(&[status, file_type])
            .inc();

        self.indexing_duration_seconds
            .with_label_values(&["swiftide", file_type])
            .observe(duration_secs);
    }

    /// Increment indexing file count
    pub fn increment_indexed_files(&self, status: &str, file_type: &str) {
        if !self.config.enabled {
            return;
        }

        self.indexing_files_total
            .with_label_values(&[status, file_type])
            .inc();
    }

    // === Search Metrics ===

    /// Record a search operation
    pub fn record_search(
        &self,
        collection: &str,
        search_type: &str,
        status: &str,
        duration_secs: f64,
    ) {
        if !self.config.enabled {
            return;
        }

        self.search_requests_total
            .with_label_values(&[collection, search_type, status])
            .inc();

        self.search_latency_seconds
            .with_label_values(&[collection, search_type])
            .observe(duration_secs);
    }

    // === MCP Metrics ===

    /// Record an MCP tool call
    pub fn record_mcp_call(&self, tool_name: &str, status: &str, duration_secs: f64) {
        if !self.config.enabled {
            return;
        }

        self.mcp_tool_calls_total
            .with_label_values(&[tool_name, status])
            .inc();

        self.mcp_tool_latency_seconds
            .with_label_values(&[tool_name])
            .observe(duration_secs);
    }

    /// Increment MCP tool call count
    pub fn increment_mcp_calls(&self, tool_name: &str, status: &str) {
        if !self.config.enabled {
            return;
        }

        self.mcp_tool_calls_total
            .with_label_values(&[tool_name, status])
            .inc();
    }

    // === Embedding Metrics ===

    /// Record an embedding operation
    pub fn record_embedding(&self, duration_secs: f64) {
        if !self.config.enabled {
            return;
        }

        self.embedding_requests_total.inc();
        self.embedding_latency_seconds.observe(duration_secs);
    }

    // === Error Metrics ===

    /// Record an error
    pub fn record_error(&self, error_type: &str, component: &str) {
        if !self.config.enabled {
            return;
        }

        self.errors_total
            .with_label_values(&[error_type, component])
            .inc();
    }

    // === Session Metrics ===

    /// Set the number of active sessions
    pub fn set_active_sessions(&self, count: i64) {
        if !self.config.enabled {
            return;
        }

        self.active_sessions.set(count as f64);
    }

    /// Increment active sessions
    pub fn increment_sessions(&self) {
        if !self.config.enabled {
            return;
        }

        self.active_sessions.inc();
    }

    /// Decrement active sessions
    pub fn decrement_sessions(&self) {
        if !self.config.enabled {
            return;
        }

        self.active_sessions.dec();
    }

    // === Collection Metrics ===

    /// Set collection size
    pub fn set_collection_size(&self, collection: &str, size_bytes: i64) {
        if !self.config.enabled {
            return;
        }

        self.collection_size_bytes
            .with_label_values(&[collection])
            .set(size_bytes as f64);
    }

    /// Set vector count for a collection
    pub fn set_vector_count(&self, collection: &str, count: i64) {
        if !self.config.enabled {
            return;
        }

        self.vector_count
            .with_label_values(&[collection])
            .set(count as f64);
    }

    // === Export ===

    /// Export metrics in Prometheus text format
    pub fn export(&self) -> anyhow::Result<String> {
        let encoder = TextEncoder::new();
        let metric_families = self.registry.gather();
        let mut buffer = Vec::new();
        encoder.encode(&metric_families, &mut buffer)?;
        Ok(String::from_utf8(buffer)?)
    }

    /// Get the Prometheus registry (for custom integrations)
    pub fn registry(&self) -> &Registry {
        &self.registry
    }
}

/// Timer utility for measuring operation duration
pub struct Timer {
    start: std::time::Instant,
}

impl Timer {
    /// Start a new timer
    pub fn start() -> Self {
        Self {
            start: std::time::Instant::now(),
        }
    }

    /// Get elapsed time in seconds
    pub fn elapsed_secs(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// Stop the timer and return elapsed seconds
    pub fn stop(self) -> f64 {
        self.elapsed_secs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_metrics_creation() {
        let config = MetricsConfig {
            enabled: true,
            ..Default::default()
        };

        let metrics = Metrics::new(&config).unwrap();
        assert!(metrics.is_enabled());
    }

    #[test]
    fn test_metrics_recording() {
        let config = MetricsConfig {
            enabled: true,
            ..Default::default()
        };

        let metrics = Metrics::new(&config).unwrap();

        // Record some metrics
        metrics.record_search("test_collection", "semantic", "success", 0.1);
        metrics.record_mcp_call("search_code", "success", 0.05);
        metrics.record_indexing("success", "rs", 1.5);
        metrics.record_embedding(0.02);
        metrics.record_error("timeout", "search");

        // Should be able to export
        let output = metrics.export().unwrap();
        assert!(output.contains("ctx_search_requests_total"));
        assert!(output.contains("ctx_mcp_tool_calls_total"));
    }

    #[test]
    fn test_disabled_metrics() {
        let config = MetricsConfig {
            enabled: false,
            ..Default::default()
        };

        let metrics = Metrics::new(&config).unwrap();
        assert!(!metrics.is_enabled());

        // Should be safe to call when disabled (no-op)
        metrics.record_search("test", "semantic", "success", 0.1);
        metrics.record_mcp_call("test", "success", 0.1);
    }

    #[test]
    fn test_timer() {
        let timer = Timer::start();
        std::thread::sleep(std::time::Duration::from_millis(10));
        let elapsed = timer.stop();
        assert!(elapsed >= 0.01);
    }

    #[test]
    fn test_session_gauges() {
        let config = MetricsConfig {
            enabled: true,
            ..Default::default()
        };

        let metrics = Metrics::new(&config).unwrap();

        metrics.increment_sessions();
        metrics.increment_sessions();
        metrics.decrement_sessions();

        let output = metrics.export().unwrap();
        assert!(output.contains("ctx_active_sessions"));
    }
}
