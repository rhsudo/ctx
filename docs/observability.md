# Observability Guide

This guide covers the observability infrastructure for ctx, including tracing, metrics, logging, and testing.

## Overview

The ctx observability stack provides:

- **Distributed Tracing** - Langfuse integration for tracing operations across indexing, search, and MCP tools
- **Metrics** - Prometheus-compatible metrics for monitoring request rates, latencies, and errors
- **Structured Logging** - JSON logging with Loki integration for log aggregation
- **Quality Testing** - YAML-based test framework for validating search quality
- **Performance Benchmarks** - Criterion benchmarks for tracking performance regressions

## Quick Start

### Local Observability Stack

Start the local observability stack with Docker Compose:

```bash
docker-compose -f docker-compose.observability.yml up -d
```

This starts:
- **Qdrant** - Vector store on port 6334
- **Loki** - Log aggregation on port 3100
- **Prometheus** - Metrics on port 9090
- **Grafana** - Dashboards on port 3000 (admin/admin)

### Enable Observability in ctx

Add to your `~/.ctx.toml`:

```toml
[observability]
enabled = true

[observability.tracing]
enabled = true
provider = "langfuse"
endpoint = "https://cloud.langfuse.com"
# Or self-hosted: endpoint = "http://localhost:3000"
sample_rate = 1.0

[observability.metrics]
enabled = true
endpoint = "0.0.0.0:9091"

[observability.logging]
format = "json"
loki_enabled = true
loki_endpoint = "http://localhost:3100"
```

## Tracing

### Langfuse Integration

Langfuse provides distributed tracing for AI/LLM operations. To use:

1. Create a Langfuse account at https://cloud.langfuse.com
2. Get your API keys from Project Settings
3. Set environment variables:

```bash
export LANGFUSE_PUBLIC_KEY="pk-..."
export LANGFUSE_SECRET_KEY="sk-..."
```

Or add to config:

```toml
[observability.tracing]
enabled = true
provider = "langfuse"
public_key = "pk-..."
secret_key = "sk-..."
```

### Traced Operations

The following operations are automatically traced:
- Indexing pipelines (file processing, embedding generation)
- Search queries (semantic, hybrid, reranking)
- MCP tool calls (all 20+ tools)
- LLM completions (answer generation, synthesis)

### Viewing Traces

Open Langfuse dashboard to see:
- Request timelines with nested spans
- Operation durations and latencies
- Error traces and debugging info
- Token counts for LLM operations

## Metrics

### Available Metrics

**Counters:**
- `ctx_indexing_files_total{status, file_type}` - Files indexed
- `ctx_search_requests_total{collection, search_type, status}` - Search requests
- `ctx_mcp_tool_calls_total{tool_name, status}` - MCP tool invocations
- `ctx_embedding_requests_total` - Embedding API calls
- `ctx_errors_total{error_type, component}` - Errors by type

**Histograms:**
- `ctx_indexing_duration_seconds{pipeline, file_type}` - Indexing time
- `ctx_search_latency_seconds{collection, search_type}` - Search latency
- `ctx_mcp_tool_latency_seconds{tool_name}` - Tool execution time
- `ctx_embedding_latency_seconds` - Embedding generation time

**Gauges:**
- `ctx_active_sessions` - Current active sessions
- `ctx_collection_size_bytes{collection}` - Collection size
- `ctx_vector_count{collection}` - Vector count per collection

### Prometheus Integration

Configure Prometheus to scrape ctx metrics:

```yaml
# prometheus.yml
scrape_configs:
  - job_name: "ctx"
    static_configs:
      - targets: ["host.docker.internal:9091"]
    metrics_path: /metrics
    scrape_interval: 10s
```

### Grafana Dashboards

Import the pre-built dashboard from `observability/grafana/dashboards/ctx-overview.json`.

The dashboard includes:
- Search request rate and latency
- MCP tool usage breakdown
- Error rate monitoring
- Active sessions and vector counts

## Logging

### Structured Logging

Enable JSON logging for production:

```toml
[observability.logging]
format = "json"
```

Log output includes:
- Timestamp
- Log level
- Trace ID (for correlation)
- Structured metadata

### Loki Integration

Stream logs to Loki for aggregation:

```toml
[observability.logging]
loki_enabled = true
loki_endpoint = "http://localhost:3100"
loki_labels = { service = "ctx", environment = "production" }
```

Query logs in Grafana with LogQL:

```logql
{service="ctx"} |= "error"
{service="ctx"} | json | level="error"
{service="ctx"} | json | trace_id="abc123"
```

## Quality Testing

### Test Format

Quality tests are defined in YAML:

```yaml
# tests/quality/search_tests.yaml
name: "Search Quality Tests"
defaults:
  collection: "my_project"
  limit: 10

tests:
  - name: "Find authentication code"
    query: "authentication login implementation"
    assertions:
      - type: not_empty
      - type: contains_file
        pattern: "auth/*.rs"
      - type: score_above
        threshold: 0.7
      - type: max_latency
        ms: 2000
```

### Assertion Types

| Type | Description | Parameters |
|------|-------------|------------|
| `not_empty` | Results not empty | - |
| `contains_file` | Result contains file | `pattern` |
| `contains_snippet` | Contains code snippet | `snippet`, `case_sensitive` |
| `contains_text` | Contains text | `text`, `case_sensitive` |
| `score_above` | Top score above threshold | `threshold` |
| `result_count` | Count within range | `min`, `max` |
| `file_ranking` | Files in order | `files`, `strict` |
| `max_latency` | Under latency threshold | `ms` |
| `no_errors` | No errors present | - |
| `contains_symbol` | Contains symbol | `name`, `kind` |
| `regex` | Matches regex | `pattern` |

### Running Tests

```bash
# Run quality tests (when implemented in CLI)
ctx test quality tests/quality/
```

## Performance Benchmarks

### Running Benchmarks

```bash
# Run all benchmarks
cargo bench -p ctx-search

# Run specific benchmark
cargo bench -p ctx-search -- search_bench

# With baseline comparison
cargo bench -p ctx-search -- --save-baseline main
cargo bench -p ctx-search -- --baseline main
```

### Available Benchmarks

- `search_setup` - Configuration loading
- `query_parsing` - Query tokenization
- `embedding_generation` - Embedding overhead
- `result_ranking` - Score-based sorting
- `rrf_merge` - Hybrid search fusion
- `file_matching` - Pattern matching

### Performance Targets

| Operation | Target p95 | Target p99 |
|-----------|-----------|-----------|
| Simple search | 200ms | 500ms |
| Hybrid search | 500ms | 1000ms |
| MCP tool call | 100ms | 250ms |
| Embedding (single) | 50ms | 100ms |

## Troubleshooting

### No Traces Appearing

1. Check `LANGFUSE_PUBLIC_KEY` and `LANGFUSE_SECRET_KEY` are set
2. Verify `observability.tracing.enabled = true`
3. Check network connectivity to Langfuse endpoint

### Metrics Not Scraped

1. Ensure metrics endpoint is accessible: `curl http://localhost:9091/metrics`
2. Check Prometheus configuration
3. Verify firewall rules allow scraping

### Logs Not in Loki

1. Check Loki is running: `curl http://localhost:3100/ready`
2. Verify `loki_enabled = true` in config
3. Check log format is "json"

## Production Deployment

### Recommended Configuration

```toml
[observability]
enabled = true

[observability.tracing]
enabled = true
provider = "langfuse"
endpoint = "https://cloud.langfuse.com"
sample_rate = 0.1  # Sample 10% of requests

[observability.metrics]
enabled = true
endpoint = "0.0.0.0:9091"

[observability.logging]
format = "json"
loki_enabled = true
loki_endpoint = "https://loki.your-domain.com"
```

### Security Considerations

- Use environment variables for sensitive keys
- Enable TLS for all endpoints in production
- Restrict metrics endpoint access
- Consider sampling for high-volume operations
