//! Log parsing example
//!
//! This example demonstrates how to:
//! 1. Parse various log formats (JSON, text, syslog)
//! 2. Extract timestamps, levels, services, and trace IDs
//! 3. Filter and analyze log entries
//!
//! # Running this example
//!
//! ```bash
//! cargo run --example log_parsing
//! ```

use ctx::logs::{LogLevel, LogParser};

fn main() -> anyhow::Result<()> {
    println!("=== Log Parsing Example ===\n");

    let parser = LogParser::default();

    // Example 1: JSON structured logs
    println!("1. Parsing JSON structured logs:");
    let json_logs = r#"{"timestamp":"2024-01-15T10:30:00.123Z","level":"ERROR","message":"Connection refused to database","service":"api-gateway","trace_id":"abc123"}
{"timestamp":"2024-01-15T10:30:00.456Z","level":"WARN","message":"Retrying connection","service":"api-gateway","trace_id":"abc123"}
{"timestamp":"2024-01-15T10:30:01.789Z","level":"INFO","message":"Connection established","service":"api-gateway","trace_id":"abc123"}"#;

    let entries = parser.parse_content(json_logs, "app.log", None)?;
    for entry in &entries {
        println!(
            "  [{:?}] {} - {} (trace: {:?})",
            entry.level,
            entry.service.as_deref().unwrap_or("unknown"),
            entry.message,
            entry.trace_id
        );
    }
    println!();

    // Example 2: Plain text logs with common format
    println!("2. Parsing plain text logs:");
    let text_logs = r#"2024-01-15T10:30:00Z ERROR [auth-service] User authentication failed: invalid credentials
2024-01-15T10:30:01Z INFO [auth-service] User login attempt from IP 192.168.1.1
2024-01-15T10:30:02Z WARN [rate-limiter] Rate limit approaching for user_id=42"#;

    let entries = parser.parse_content(text_logs, "service.log", None)?;
    for entry in &entries {
        println!(
            "  {} | {} | {}",
            entry
                .timestamp
                .map(|t| t.format("%H:%M:%S").to_string())
                .unwrap_or_default(),
            entry.level,
            entry.message.chars().take(60).collect::<String>()
        );
    }
    println!();

    // Example 3: Filter by log level
    println!("3. Filtering ERROR entries:");
    let mixed_logs = r#"2024-01-15T10:30:00Z DEBUG Starting request processing
2024-01-15T10:30:00Z INFO Request received: GET /api/users
2024-01-15T10:30:01Z ERROR Database query failed: timeout after 30s
2024-01-15T10:30:02Z WARN Response time exceeded threshold
2024-01-15T10:30:03Z ERROR Failed to send notification: connection reset"#;

    let entries = parser.parse_content(mixed_logs, "api.log", None)?;
    let errors: Vec<_> = entries
        .iter()
        .filter(|e| e.level >= LogLevel::Error)
        .collect();

    println!(
        "  Found {} error entries out of {} total:",
        errors.len(),
        entries.len()
    );
    for error in errors {
        println!("    - {}", error.message);
    }
    println!();

    // Example 4: Extract trace IDs for distributed tracing
    println!("4. Extracting trace IDs for correlation:");
    let distributed_logs = r#"{"timestamp":"2024-01-15T10:30:00Z","level":"INFO","message":"Request started","service":"gateway","trace_id":"trace-001","request_id":"req-abc"}
{"timestamp":"2024-01-15T10:30:00Z","level":"INFO","message":"Calling user service","service":"gateway","trace_id":"trace-001"}
{"timestamp":"2024-01-15T10:30:00Z","level":"INFO","message":"Received request","service":"user-svc","trace_id":"trace-001"}
{"timestamp":"2024-01-15T10:30:01Z","level":"ERROR","message":"User not found","service":"user-svc","trace_id":"trace-001"}
{"timestamp":"2024-01-15T10:30:01Z","level":"ERROR","message":"Upstream error: 404","service":"gateway","trace_id":"trace-001"}"#;

    let entries = parser.parse_content(distributed_logs, "distributed.log", None)?;

    // Group by trace ID
    let mut traces: std::collections::HashMap<String, Vec<_>> = std::collections::HashMap::new();
    for entry in &entries {
        if let Some(ref trace_id) = entry.trace_id {
            traces.entry(trace_id.clone()).or_default().push(entry);
        }
    }

    for (trace_id, trace_entries) in &traces {
        let services: std::collections::HashSet<_> = trace_entries
            .iter()
            .filter_map(|e| e.service.as_ref())
            .collect();
        println!(
            "  Trace {} spans {} services: {:?}",
            trace_id,
            services.len(),
            services
        );
        for entry in trace_entries {
            println!(
                "    [{:?}] {} - {}",
                entry.level,
                entry.service.as_deref().unwrap_or("?"),
                entry.message
            );
        }
    }

    println!("\n=== Example complete ===");
    Ok(())
}
