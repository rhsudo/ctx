# Testing Guide

This document describes the testing infrastructure for ctx, including unit tests, integration tests, quality tests, and end-to-end workflow tests.

## Test Structure

```
tests/
├── mcp/                    # MCP protocol tests
│   ├── mod.rs
│   ├── mock_client.rs      # Mock MCP client for testing
│   ├── protocol_tests.rs   # Protocol compliance tests
│   └── tool_tests.rs       # Individual tool tests
├── e2e/                    # End-to-end workflow tests
│   ├── mod.rs
│   ├── helpers.rs          # E2E test utilities
│   └── workflow_tests.rs   # Workflow test scenarios
├── quality/                # Quality test definitions (YAML)
│   ├── search_tests.yaml
│   └── mcp_tests.yaml
├── mcp_test.rs            # MCP integration tests
├── config_test.rs         # Configuration tests
└── ...                    # Other test files
```

## Running Tests

### Unit Tests (Fast)

```bash
# Run all unit tests
cargo test --workspace

# Run tests for a specific package
cargo test -p ctx-core

# Run with testing feature
cargo test -p ctx-core --features testing
```

### Integration Tests

Integration tests require external services (Qdrant, embedding endpoint).

```bash
# Start required services
docker-compose -f docker-compose.observability.yml up -d qdrant

# Run integration tests
cargo test --workspace -- --ignored
```

### Quality Tests

```bash
# Run quality testing framework tests
cargo test -p ctx-core --features testing quality

# The quality test framework can also be used programmatically
# See: packages/ctx-core/src/testing/quality.rs
```

### Benchmarks

```bash
# Run all benchmarks
cargo bench -p ctx-search

# Run specific benchmark
cargo bench -p ctx-search -- search_bench

# Save baseline for comparison
cargo bench -p ctx-search -- --save-baseline main

# Compare against baseline
cargo bench -p ctx-search -- --baseline main
```

### MCP Protocol Tests

```bash
# Run MCP-specific tests
cargo test --workspace mcp

# Run with verbose output
cargo test --workspace mcp -- --nocapture
```

### E2E Workflow Tests

```bash
# Run E2E tests (requires services)
cargo test e2e -- --ignored

# Run with timing output
cargo test e2e -- --ignored --nocapture
```

## Writing Tests

### Unit Tests

Unit tests should be fast, isolated, and not require external services.

```rust
#[test]
fn test_config_defaults() {
    let config = Config::default();
    assert_eq!(config.search.default_limit, 10);
}
```

### Integration Tests

Mark tests that require external services with `#[ignore]`.

```rust
#[test]
#[ignore] // Requires Qdrant
fn test_search_with_real_index() {
    // Test implementation
}
```

### Quality Tests (YAML)

Define search quality tests in YAML format:

```yaml
name: "Search Quality Tests"
defaults:
  collection: "test_collection"
  limit: 10

tests:
  - name: "Find authentication code"
    query: "authentication login"
    assertions:
      - type: not_empty
      - type: contains_file
        pattern: "auth/*.rs"
      - type: score_above
        threshold: 0.7
```

### Assertion Types

| Type | Description | Parameters |
|------|-------------|------------|
| `not_empty` | Results not empty | - |
| `contains_file` | Contains file matching pattern | `pattern` |
| `contains_snippet` | Contains code snippet | `snippet`, `case_sensitive` |
| `score_above` | Top score above threshold | `threshold` |
| `result_count` | Count in range | `min`, `max` |
| `max_latency` | Under latency threshold | `ms` |

### MCP Tool Tests

Use the test registry for comprehensive tool testing:

```rust
use crate::mcp::tool_tests::ToolTestRegistry;

let registry = ToolTestRegistry::new();
let cases = registry.get_test_cases("search_code").unwrap();

for case in cases {
    // Test valid and invalid cases
    if case.expected_success {
        // Assert success
    } else {
        // Assert expected error
    }
}
```

### E2E Workflow Tests

Use the helpers for E2E testing:

```rust
use crate::e2e::helpers::*;

#[test]
#[ignore]
fn test_my_workflow() {
    let rt = Runtime::new().unwrap();
    rt.block_on(async {
        let config = E2ETestConfig::default();
        let status = config.check_services();

        if !status.all_available() {
            println!("Skipping: services unavailable");
            return;
        }

        let mut timer = WorkflowTimer::new();

        // Create test codebase
        timer.start_step("setup");
        let codebase = TestCodebase::rust_project();
        timer.end_step(true);

        // ... rest of workflow
    });
}
```

## Test Fixtures

Pre-built test fixtures are available in the testing module:

```rust
use ctx_core::testing::fixtures::*;

// Get a minimal Rust project fixture
let fixture = TestFixtureBuilder::minimal_rust_project();

// Get a TypeScript React project
let fixture = TestFixtureBuilder::typescript_react_project();

// Get a Python project
let fixture = TestFixtureBuilder::python_project();
```

## CI/CD Integration

Tests are run automatically in GitHub Actions:

- **Unit Tests**: Run on every push/PR
- **Integration Tests**: Run with Qdrant service container
- **Quality Tests**: Run the quality test framework
- **Benchmarks**: Run on main branch, results uploaded as artifacts
- **MCP Tests**: Protocol compliance testing

See `.github/workflows/test.yml` for the full configuration.

## Local Development

### Start Services

```bash
# Start full observability stack
docker-compose -f docker-compose.observability.yml up -d

# Check service status
docker-compose -f docker-compose.observability.yml ps
```

### Environment Variables

| Variable | Description | Default |
|----------|-------------|---------|
| `QDRANT_URL` | Qdrant endpoint | `http://localhost:6334` |
| `EMBEDDING_URL` | Embedding endpoint | `http://localhost:11434/api/embed` |
| `CHAT_URL` | Chat endpoint (optional) | - |
| `SKIP_EXTERNAL_TESTS` | Skip tests requiring services | - |

### Tips

1. **Fast Iteration**: Skip slow tests with `cargo test -- --skip ignored`
2. **Single Test**: `cargo test test_name -- --exact`
3. **Verbose Output**: `cargo test -- --nocapture`
4. **Parallel Control**: `cargo test -- --test-threads=1`
