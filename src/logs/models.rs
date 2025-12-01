//! Data models for log analysis

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::debug::{InvestigationStep, LikelyCause};
use crate::mcp::CodeReference;

/// Log severity levels
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
    Fatal,
}

impl LogLevel {
    /// Parse a log level from a string (case-insensitive)
    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_uppercase().as_str() {
            "TRACE" | "TRC" => Some(Self::Trace),
            "DEBUG" | "DBG" => Some(Self::Debug),
            "INFO" | "INF" => Some(Self::Info),
            "WARN" | "WARNING" | "WRN" => Some(Self::Warn),
            "ERROR" | "ERR" => Some(Self::Error),
            "FATAL" | "CRITICAL" | "CRIT" | "FTL" => Some(Self::Fatal),
            _ => None,
        }
    }

    /// Parse numeric severity (syslog-style, lower = more severe)
    pub fn from_numeric(n: u8) -> Option<Self> {
        match n {
            0 | 1 | 2 => Some(Self::Fatal),    // Emergency, Alert, Critical
            3 => Some(Self::Error),             // Error
            4 => Some(Self::Warn),              // Warning
            5 | 6 => Some(Self::Info),          // Notice, Informational
            7 => Some(Self::Debug),             // Debug
            _ => None,
        }
    }
}

impl std::fmt::Display for LogLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Trace => write!(f, "TRACE"),
            Self::Debug => write!(f, "DEBUG"),
            Self::Info => write!(f, "INFO"),
            Self::Warn => write!(f, "WARN"),
            Self::Error => write!(f, "ERROR"),
            Self::Fatal => write!(f, "FATAL"),
        }
    }
}

impl Default for LogLevel {
    fn default() -> Self {
        Self::Info
    }
}

/// A parsed log entry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    /// Timestamp if available
    pub timestamp: Option<DateTime<Utc>>,
    /// Log severity level
    pub level: LogLevel,
    /// The log message content
    pub message: String,
    /// Source log file path
    pub source_file: String,
    /// Line number in the source file
    pub line_number: u32,
    /// Service name (extracted or inferred)
    pub service: Option<String>,
    /// Distributed tracing ID if present
    pub trace_id: Option<String>,
    /// The original raw log line
    pub raw: String,
    /// Additional extracted fields (for JSON logs)
    #[serde(default)]
    pub fields: std::collections::HashMap<String, String>,
}

impl LogEntry {
    /// Create a new log entry with minimal fields
    pub fn new(message: String, source_file: String, line_number: u32, raw: String) -> Self {
        Self {
            timestamp: None,
            level: LogLevel::Info,
            message,
            source_file,
            line_number,
            service: None,
            trace_id: None,
            raw,
            fields: std::collections::HashMap::new(),
        }
    }

    /// Check if this entry contains an error
    pub fn is_error(&self) -> bool {
        matches!(self.level, LogLevel::Error | LogLevel::Fatal)
    }
}

/// A reference to a specific log entry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogReference {
    /// Source log file path
    pub source_file: String,
    /// Line number in the source file
    pub line_number: u32,
    /// Timestamp if available
    pub timestamp: Option<DateTime<Utc>>,
    /// Log level
    pub level: LogLevel,
    /// The log message
    pub message: String,
    /// Service name if known
    pub service: Option<String>,
}

impl From<&LogEntry> for LogReference {
    fn from(entry: &LogEntry) -> Self {
        Self {
            source_file: entry.source_file.clone(),
            line_number: entry.line_number,
            timestamp: entry.timestamp,
            level: entry.level,
            message: entry.message.clone(),
            service: entry.service.clone(),
        }
    }
}

/// An event in the analysis timeline
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimelineEvent {
    /// Timestamp of the event
    pub timestamp: Option<DateTime<Utc>>,
    /// Description of what happened
    pub description: String,
    /// Service where this occurred
    pub service: Option<String>,
    /// Log level
    pub level: LogLevel,
    /// Source log reference
    pub log_ref: LogReference,
}

/// Correlation between events across services
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Correlation {
    /// Correlation type (e.g., "trace_id", "timestamp_proximity", "causal")
    pub correlation_type: String,
    /// The correlation key (e.g., trace ID value)
    pub key: String,
    /// Related log entries
    pub entries: Vec<LogReference>,
    /// Description of the correlation
    pub description: String,
}

/// Result of log analysis
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogAnalysis {
    /// One-line summary of the analysis
    pub summary: String,
    /// Ordered timeline of significant events
    pub timeline: Vec<TimelineEvent>,
    /// Ranked list of likely root causes
    pub likely_causes: Vec<LikelyCause>,
    /// Relevant code from indexed codebases
    pub relevant_code: Vec<CodeReference>,
    /// Key log entries referenced in the analysis
    pub relevant_logs: Vec<LogReference>,
    /// Cross-service correlations found
    pub cross_service_correlations: Vec<Correlation>,
    /// Suggested investigation steps
    pub investigation_steps: Vec<InvestigationStep>,
}

impl Default for LogAnalysis {
    fn default() -> Self {
        Self {
            summary: String::new(),
            timeline: Vec::new(),
            likely_causes: Vec::new(),
            relevant_code: Vec::new(),
            relevant_logs: Vec::new(),
            cross_service_correlations: Vec::new(),
            investigation_steps: Vec::new(),
        }
    }
}

