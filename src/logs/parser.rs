//! Format-agnostic log parser with configurable patterns

use anyhow::Result;
use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use regex::Regex;
use std::collections::HashMap;
use std::path::Path;

use super::models::{LogEntry, LogLevel};

/// Configuration for log parsing
#[derive(Debug, Clone)]
pub struct ParserConfig {
    /// Custom timestamp formats to try (in order)
    pub timestamp_formats: Vec<String>,
    /// Custom regex patterns for parsing (name -> pattern)
    pub custom_patterns: Vec<(String, String)>,
    /// Default service name if not extractable
    pub default_service: Option<String>,
}

impl Default for ParserConfig {
    fn default() -> Self {
        Self {
            timestamp_formats: vec![
                // ISO 8601 variants
                "%Y-%m-%dT%H:%M:%S%.fZ".to_string(),
                "%Y-%m-%dT%H:%M:%S%.f%:z".to_string(),
                "%Y-%m-%dT%H:%M:%S%:z".to_string(),
                "%Y-%m-%dT%H:%M:%SZ".to_string(),
                "%Y-%m-%d %H:%M:%S%.f".to_string(),
                "%Y-%m-%d %H:%M:%S".to_string(),
                // Common log formats
                "%d/%b/%Y:%H:%M:%S %z".to_string(), // Apache
                "%b %d %H:%M:%S".to_string(),       // Syslog (no year)
            ],
            custom_patterns: Vec::new(),
            default_service: None,
        }
    }
}

/// Format-agnostic log parser
pub struct LogParser {
    config: ParserConfig,
    // Compiled regex patterns
    json_pattern: Regex,
    timestamp_pattern: Regex,
    level_pattern: Regex,
    trace_id_patterns: Vec<Regex>,
}

impl LogParser {
    pub fn new(config: ParserConfig) -> Self {
        Self {
            config,
            // Match JSON objects at start of line
            json_pattern: Regex::new(r"^\s*\{.*\}\s*$").unwrap(),
            // Common timestamp patterns to extract
            timestamp_pattern: Regex::new(
                r"(?x)
                # ISO 8601
                (\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:?\d{2})?)
                |
                # Unix timestamp (10 or 13 digits)
                \b(\d{10}(?:\d{3})?)\b
                |
                # Common log format date
                (\d{2}/\w{3}/\d{4}:\d{2}:\d{2}:\d{2}\s*[+-]?\d{4})
                |
                # Syslog style
                (\w{3}\s+\d{1,2}\s+\d{2}:\d{2}:\d{2})
                "
            ).unwrap(),
            // Log level patterns
            level_pattern: Regex::new(
                r"(?i)\b(TRACE|TRC|DEBUG|DBG|INFO|INF|WARN|WARNING|WRN|ERROR|ERR|FATAL|CRITICAL|CRIT|FTL)\b"
            ).unwrap(),
            // Trace ID patterns (common distributed tracing formats)
            trace_id_patterns: vec![
                Regex::new(r#"(?i)(?:trace[_-]?id|x-trace-id|traceid)["']?\s*[:=]\s*["']?([a-f0-9-]{16,36})"#).unwrap(),
                Regex::new(r#"(?i)(?:request[_-]?id|req[_-]?id)["']?\s*[:=]\s*["']?([a-f0-9-]{16,36})"#).unwrap(),
                Regex::new(r#"(?i)(?:correlation[_-]?id|corr[_-]?id)["']?\s*[:=]\s*["']?([a-f0-9-]{16,36})"#).unwrap(),
            ],
        }
    }

    /// Parse a log file into entries
    pub fn parse_file(&self, path: &Path) -> Result<Vec<LogEntry>> {
        let content = std::fs::read_to_string(path)?;
        let source_file = path.to_string_lossy().to_string();

        // Infer service name from path
        let service = self.infer_service_from_path(path);

        self.parse_content(&content, &source_file, service)
    }

    /// Parse log content from a string
    pub fn parse_content(
        &self,
        content: &str,
        source_file: &str,
        service: Option<String>,
    ) -> Result<Vec<LogEntry>> {
        let mut entries = Vec::new();

        for (line_num, line) in content.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }

            let mut entry = if self.json_pattern.is_match(line) {
                self.parse_json_line(line, source_file, line_num as u32 + 1)?
            } else {
                self.parse_text_line(line, source_file, line_num as u32 + 1)
            };

            // Apply service from path if not extracted
            if entry.service.is_none() {
                entry.service = service
                    .clone()
                    .or_else(|| self.config.default_service.clone());
            }

            entries.push(entry);
        }

        Ok(entries)
    }

    /// Parse a JSON structured log line
    fn parse_json_line(&self, line: &str, source_file: &str, line_number: u32) -> Result<LogEntry> {
        let json: serde_json::Value = serde_json::from_str(line)?;
        let obj = json.as_object();

        // Extract timestamp from common fields
        let timestamp = obj.and_then(|o| {
            o.get("timestamp")
                .or_else(|| o.get("time"))
                .or_else(|| o.get("@timestamp"))
                .or_else(|| o.get("ts"))
                .and_then(|v| self.parse_timestamp_value(v))
        });

        // Extract level
        let level = obj
            .and_then(|o| {
                o.get("level")
                    .or_else(|| o.get("severity"))
                    .or_else(|| o.get("lvl"))
            })
            .and_then(|v| match v {
                serde_json::Value::String(s) => LogLevel::parse(s),
                serde_json::Value::Number(n) => {
                    n.as_u64().and_then(|n| LogLevel::from_numeric(n as u8))
                }
                _ => None,
            })
            .unwrap_or_default();

        // Extract message
        let message = obj
            .and_then(|o| {
                o.get("message")
                    .or_else(|| o.get("msg"))
                    .or_else(|| o.get("body"))
            })
            .and_then(|v| v.as_str())
            .unwrap_or(line)
            .to_string();

        // Extract service
        let service = obj.and_then(|o| {
            o.get("service")
                .or_else(|| o.get("service_name"))
                .or_else(|| o.get("app"))
                .or_else(|| o.get("application"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        });

        // Extract trace ID
        let trace_id = obj.and_then(|o| {
            o.get("trace_id")
                .or_else(|| o.get("traceId"))
                .or_else(|| o.get("request_id"))
                .or_else(|| o.get("requestId"))
                .or_else(|| o.get("correlation_id"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        });

        // Collect additional fields
        let mut fields = HashMap::new();
        if let Some(o) = obj {
            for (k, v) in o {
                let key = k.to_string();
                if ![
                    "timestamp",
                    "time",
                    "@timestamp",
                    "ts",
                    "level",
                    "severity",
                    "lvl",
                    "message",
                    "msg",
                    "body",
                    "service",
                    "service_name",
                    "app",
                    "application",
                    "trace_id",
                    "traceId",
                    "request_id",
                    "requestId",
                    "correlation_id",
                ]
                .contains(&key.as_str())
                {
                    if let Some(s) = v.as_str() {
                        fields.insert(key, s.to_string());
                    } else if !v.is_object() && !v.is_array() {
                        fields.insert(key, v.to_string());
                    }
                }
            }
        }

        Ok(LogEntry {
            timestamp,
            level,
            message,
            source_file: source_file.to_string(),
            line_number,
            service,
            trace_id,
            raw: line.to_string(),
            fields,
        })
    }

    /// Parse a plain text log line
    fn parse_text_line(&self, line: &str, source_file: &str, line_number: u32) -> LogEntry {
        // Extract timestamp
        let timestamp = self.extract_timestamp(line);

        // Extract log level
        let level = self
            .level_pattern
            .find(line)
            .and_then(|m| LogLevel::parse(m.as_str()))
            .unwrap_or_default();

        // Extract trace ID
        let trace_id = self.extract_trace_id(line);

        // Extract service from content if possible
        let service = self.extract_service_from_content(line);

        // The message is the whole line (we keep it simple)
        let message = line.to_string();

        LogEntry {
            timestamp,
            level,
            message,
            source_file: source_file.to_string(),
            line_number,
            service,
            trace_id,
            raw: line.to_string(),
            fields: HashMap::new(),
        }
    }

    /// Extract timestamp from a log line
    fn extract_timestamp(&self, line: &str) -> Option<DateTime<Utc>> {
        // Try regex patterns first
        if let Some(caps) = self.timestamp_pattern.captures(line) {
            for i in 1..=4 {
                if let Some(m) = caps.get(i) {
                    let ts_str = m.as_str();

                    // Check for unix timestamp
                    if ts_str.chars().all(|c| c.is_ascii_digit()) {
                        if let Ok(ts) = ts_str.parse::<i64>() {
                            let (secs, nanos) = if ts > 1_000_000_000_000 {
                                // Milliseconds
                                (ts / 1000, ((ts % 1000) * 1_000_000) as u32)
                            } else {
                                // Seconds
                                (ts, 0)
                            };
                            if let Some(dt) = DateTime::from_timestamp(secs, nanos) {
                                return Some(dt);
                            }
                        }
                    }

                    // Try configured formats
                    for fmt in &self.config.timestamp_formats {
                        if let Ok(dt) = DateTime::parse_from_str(ts_str, fmt) {
                            return Some(dt.with_timezone(&Utc));
                        }
                        // Try without timezone info
                        if let Ok(ndt) = NaiveDateTime::parse_from_str(ts_str, fmt) {
                            return Some(Utc.from_utc_datetime(&ndt));
                        }
                    }
                }
            }
        }

        None
    }

    /// Parse a timestamp from a JSON value
    fn parse_timestamp_value(&self, value: &serde_json::Value) -> Option<DateTime<Utc>> {
        match value {
            serde_json::Value::String(s) => self.extract_timestamp(s),
            serde_json::Value::Number(n) => {
                let ts = n.as_i64()?;
                let (secs, nanos) = if ts > 1_000_000_000_000 {
                    (ts / 1000, ((ts % 1000) * 1_000_000) as u32)
                } else {
                    (ts, 0)
                };
                DateTime::from_timestamp(secs, nanos)
            }
            _ => None,
        }
    }

    /// Extract trace ID from a log line
    fn extract_trace_id(&self, line: &str) -> Option<String> {
        for pattern in &self.trace_id_patterns {
            if let Some(caps) = pattern.captures(line) {
                if let Some(m) = caps.get(1) {
                    return Some(m.as_str().to_string());
                }
            }
        }
        None
    }

    /// Try to extract service name from log content
    fn extract_service_from_content(&self, line: &str) -> Option<String> {
        // Look for common service patterns in brackets
        let bracket_pattern =
            Regex::new(r"\[([a-zA-Z][a-zA-Z0-9_-]*(?:[-_][a-zA-Z0-9]+)*)\]").ok()?;
        if let Some(caps) = bracket_pattern.captures(line) {
            if let Some(m) = caps.get(1) {
                let candidate = m.as_str();
                // Filter out obvious non-service names
                if ![
                    "main", "thread", "INFO", "DEBUG", "WARN", "ERROR", "TRACE", "FATAL",
                ]
                .contains(&candidate.to_uppercase().as_str())
                {
                    return Some(candidate.to_string());
                }
            }
        }
        None
    }

    /// Infer service name from file path
    fn infer_service_from_path(&self, path: &Path) -> Option<String> {
        // Try to get service from parent directory or filename
        let file_stem = path.file_stem()?.to_str()?;

        // Remove common suffixes
        let service = file_stem
            .trim_end_matches(".log")
            .trim_end_matches("_log")
            .trim_end_matches("-log")
            .trim_end_matches("_logs")
            .trim_end_matches("-logs");

        // If the result is too generic, try parent directory
        if [
            "app",
            "application",
            "server",
            "service",
            "main",
            "log",
            "logs",
        ]
        .contains(&service.to_lowercase().as_str())
        {
            if let Some(parent) = path.parent() {
                if let Some(parent_name) = parent.file_name() {
                    return parent_name.to_str().map(|s| s.to_string());
                }
            }
        }

        Some(service.to_string())
    }
}

impl Default for LogParser {
    fn default() -> Self {
        Self::new(ParserConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_json_log() {
        let parser = LogParser::default();
        let line = r#"{"timestamp":"2024-01-15T10:30:00Z","level":"ERROR","message":"Connection failed","service":"api-gateway"}"#;
        let entries = parser.parse_content(line, "test.log", None).unwrap();

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].level, LogLevel::Error);
        assert_eq!(entries[0].message, "Connection failed");
        assert_eq!(entries[0].service, Some("api-gateway".to_string()));
    }

    #[test]
    fn test_parse_text_log() {
        let parser = LogParser::default();
        let line = "2024-01-15T10:30:00Z ERROR [api-gateway] Connection failed to database";
        let entries = parser.parse_content(line, "test.log", None).unwrap();

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].level, LogLevel::Error);
        assert!(entries[0].timestamp.is_some());
    }

    #[test]
    fn test_log_level_parsing() {
        assert_eq!(LogLevel::parse("ERROR"), Some(LogLevel::Error));
        assert_eq!(LogLevel::parse("warn"), Some(LogLevel::Warn));
        assert_eq!(LogLevel::parse("INF"), Some(LogLevel::Info));
    }
}
