use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// Represents a debugging/search session that maintains context across tool calls
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    /// Unique session identifier
    pub id: String,

    /// When the session was created
    pub created_at: DateTime<Utc>,

    /// When the session was last accessed
    pub last_accessed: DateTime<Utc>,

    /// History of search queries performed in this session
    pub search_history: Vec<SearchHistoryEntry>,

    /// Symbols discovered during this session (function names, class names, etc.)
    pub discovered_symbols: HashSet<String>,

    /// Files that were found to be relevant during exploration
    pub relevant_files: HashSet<String>,

    /// Approaches that have been tried (for debugging sessions)
    pub tried_approaches: Vec<TriedApproach>,

    /// Approaches that failed (to avoid repeating)
    pub failed_attempts: Vec<FailedAttempt>,

    /// Key insights or findings accumulated during the session
    pub key_insights: Vec<String>,

    /// AI-generated summary of the session context (updated periodically)
    pub context_summary: Option<String>,

    /// The original problem or question being investigated
    pub problem_statement: Option<String>,

    /// Current hypothesis or direction being explored
    pub current_hypothesis: Option<String>,
}

/// A single search query in the session history
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHistoryEntry {
    /// The search query or tool call
    pub query: String,

    /// The tool that was used
    pub tool: String,

    /// When this search was performed
    pub timestamp: DateTime<Utc>,

    /// Number of results returned
    pub result_count: usize,

    /// Whether this search was considered useful
    pub was_useful: Option<bool>,

    /// Brief summary of what was found
    pub findings_summary: Option<String>,
}

/// An approach that was tried during the session
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriedApproach {
    /// Description of what was tried
    pub description: String,

    /// When it was tried
    pub timestamp: DateTime<Utc>,

    /// Whether it was successful
    pub success: Option<bool>,

    /// Outcome or result
    pub outcome: Option<String>,

    /// Related file paths
    pub related_files: Vec<String>,

    /// Related symbols
    pub related_symbols: Vec<String>,
}

/// A failed attempt that should not be repeated
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FailedAttempt {
    /// What was attempted
    pub description: String,

    /// Why it failed
    pub reason: String,

    /// When it was attempted
    pub timestamp: DateTime<Utc>,

    /// Suggestions for alternative approaches
    pub alternatives: Vec<String>,
}

/// Actions that can update a session
#[derive(Debug, Clone)]
pub enum SessionAction {
    /// Record a search query
    RecordSearch {
        query: String,
        tool: String,
        result_count: usize,
        findings_summary: Option<String>,
    },

    /// Mark a search as useful or not
    MarkSearchUsefulness { query: String, was_useful: bool },

    /// Add discovered symbols
    AddSymbols(Vec<String>),

    /// Add relevant files
    AddFiles(Vec<String>),

    /// Record an approach that was tried
    RecordApproach {
        description: String,
        success: Option<bool>,
        outcome: Option<String>,
        related_files: Vec<String>,
        related_symbols: Vec<String>,
    },

    /// Record a failed attempt
    RecordFailure {
        description: String,
        reason: String,
        alternatives: Vec<String>,
    },

    /// Add a key insight
    AddInsight(String),

    /// Update the context summary
    UpdateSummary(String),

    /// Set the problem statement
    SetProblem(String),

    /// Set current hypothesis
    SetHypothesis(String),
}

impl Session {
    /// Create a new session with the given ID
    pub fn new(id: impl Into<String>) -> Self {
        let now = Utc::now();
        Self {
            id: id.into(),
            created_at: now,
            last_accessed: now,
            search_history: Vec::new(),
            discovered_symbols: HashSet::new(),
            relevant_files: HashSet::new(),
            tried_approaches: Vec::new(),
            failed_attempts: Vec::new(),
            key_insights: Vec::new(),
            context_summary: None,
            problem_statement: None,
            current_hypothesis: None,
        }
    }

    /// Apply an action to update this session
    pub fn apply_action(&mut self, action: SessionAction) {
        self.last_accessed = Utc::now();

        match action {
            SessionAction::RecordSearch {
                query,
                tool,
                result_count,
                findings_summary,
            } => {
                self.search_history.push(SearchHistoryEntry {
                    query,
                    tool,
                    timestamp: Utc::now(),
                    result_count,
                    was_useful: None,
                    findings_summary,
                });
            }

            SessionAction::MarkSearchUsefulness { query, was_useful } => {
                if let Some(entry) = self
                    .search_history
                    .iter_mut()
                    .rev()
                    .find(|e| e.query == query)
                {
                    entry.was_useful = Some(was_useful);
                }
            }

            SessionAction::AddSymbols(symbols) => {
                self.discovered_symbols.extend(symbols);
            }

            SessionAction::AddFiles(files) => {
                self.relevant_files.extend(files);
            }

            SessionAction::RecordApproach {
                description,
                success,
                outcome,
                related_files,
                related_symbols,
            } => {
                self.tried_approaches.push(TriedApproach {
                    description,
                    timestamp: Utc::now(),
                    success,
                    outcome,
                    related_files,
                    related_symbols,
                });
            }

            SessionAction::RecordFailure {
                description,
                reason,
                alternatives,
            } => {
                self.failed_attempts.push(FailedAttempt {
                    description,
                    reason,
                    timestamp: Utc::now(),
                    alternatives,
                });
            }

            SessionAction::AddInsight(insight) => {
                self.key_insights.push(insight);
            }

            SessionAction::UpdateSummary(summary) => {
                self.context_summary = Some(summary);
            }

            SessionAction::SetProblem(problem) => {
                self.problem_statement = Some(problem);
            }

            SessionAction::SetHypothesis(hypothesis) => {
                self.current_hypothesis = Some(hypothesis);
            }
        }
    }

    /// Get a summary suitable for including in LLM prompts
    pub fn get_context_for_llm(&self, max_history: usize) -> SessionContext {
        let recent_searches: Vec<_> = self
            .search_history
            .iter()
            .rev()
            .take(max_history)
            .cloned()
            .collect();

        let recent_failures: Vec<_> = self.failed_attempts.iter().rev().take(5).cloned().collect();

        let recent_approaches: Vec<_> = self
            .tried_approaches
            .iter()
            .rev()
            .take(5)
            .cloned()
            .collect();

        SessionContext {
            session_id: self.id.clone(),
            problem_statement: self.problem_statement.clone(),
            current_hypothesis: self.current_hypothesis.clone(),
            context_summary: self.context_summary.clone(),
            search_count: self.search_history.len(),
            symbols_discovered: self.discovered_symbols.iter().cloned().collect(),
            files_explored: self.relevant_files.iter().cloned().collect(),
            recent_searches,
            recent_failures,
            recent_approaches,
            key_insights: self.key_insights.clone(),
        }
    }

    /// Generate a formatted context block for inclusion in prompts
    pub fn format_for_prompt(&self, max_history: usize) -> String {
        let mut parts = Vec::new();

        if let Some(ref problem) = self.problem_statement {
            parts.push(format!("## Problem Being Investigated\n{}", problem));
        }

        if let Some(ref hypothesis) = self.current_hypothesis {
            parts.push(format!("## Current Hypothesis\n{}", hypothesis));
        }

        if let Some(ref summary) = self.context_summary {
            parts.push(format!("## Session Context Summary\n{}", summary));
        }

        if !self.discovered_symbols.is_empty() {
            let symbols: Vec<_> = self.discovered_symbols.iter().take(20).collect();
            parts.push(format!(
                "## Key Symbols Discovered\n{}",
                symbols
                    .iter()
                    .map(|s| format!("- `{}`", s))
                    .collect::<Vec<_>>()
                    .join("\n")
            ));
        }

        if !self.relevant_files.is_empty() {
            let files: Vec<_> = self.relevant_files.iter().take(15).collect();
            parts.push(format!(
                "## Relevant Files\n{}",
                files
                    .iter()
                    .map(|f| format!("- `{}`", f))
                    .collect::<Vec<_>>()
                    .join("\n")
            ));
        }

        if !self.failed_attempts.is_empty() {
            let failures: Vec<_> = self
                .failed_attempts
                .iter()
                .rev()
                .take(5)
                .map(|f| {
                    format!(
                        "- **{}**: {} (Alternatives: {})",
                        f.description,
                        f.reason,
                        if f.alternatives.is_empty() {
                            "none suggested".to_string()
                        } else {
                            f.alternatives.join(", ")
                        }
                    )
                })
                .collect();
            parts.push(format!(
                "## Failed Approaches (Avoid Repeating)\n{}",
                failures.join("\n")
            ));
        }

        if !self.key_insights.is_empty() {
            let insights: Vec<_> = self.key_insights.iter().rev().take(10).collect();
            parts.push(format!(
                "## Key Insights\n{}",
                insights
                    .iter()
                    .map(|i| format!("- {}", i))
                    .collect::<Vec<_>>()
                    .join("\n")
            ));
        }

        if !self.search_history.is_empty() {
            let recent: Vec<_> = self
                .search_history
                .iter()
                .rev()
                .take(max_history)
                .map(|s| {
                    let useful_marker = match s.was_useful {
                        Some(true) => " ✓",
                        Some(false) => " ✗",
                        None => "",
                    };
                    format!(
                        "- [{}] `{}`: {} results{}{}",
                        s.tool,
                        s.query,
                        s.result_count,
                        useful_marker,
                        s.findings_summary
                            .as_ref()
                            .map(|f| format!(" - {}", f))
                            .unwrap_or_default()
                    )
                })
                .collect();
            parts.push(format!("## Recent Searches\n{}", recent.join("\n")));
        }

        parts.join("\n\n")
    }

    /// Check if this session has expired based on TTL
    pub fn is_expired(&self, ttl: Duration) -> bool {
        let age = Utc::now()
            .signed_duration_since(self.last_accessed)
            .to_std()
            .unwrap_or(Duration::ZERO);
        age > ttl
    }
}

/// Condensed session context for API responses
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionContext {
    pub session_id: String,
    pub problem_statement: Option<String>,
    pub current_hypothesis: Option<String>,
    pub context_summary: Option<String>,
    pub search_count: usize,
    pub symbols_discovered: Vec<String>,
    pub files_explored: Vec<String>,
    pub recent_searches: Vec<SearchHistoryEntry>,
    pub recent_failures: Vec<FailedAttempt>,
    pub recent_approaches: Vec<TriedApproach>,
    pub key_insights: Vec<String>,
}

/// Thread-safe session manager with optional file persistence
#[derive(Clone)]
pub struct SessionManager {
    sessions: Arc<RwLock<HashMap<String, Session>>>,
    ttl: Duration,
    max_history: usize,
    /// Optional directory for session persistence (CLI mode)
    persistence_dir: Option<std::path::PathBuf>,
}

impl SessionManager {
    /// Create a new session manager (in-memory only)
    pub fn new(ttl_minutes: u64, max_history: usize) -> Self {
        Self {
            sessions: Arc::new(RwLock::new(HashMap::new())),
            ttl: Duration::from_secs(ttl_minutes * 60),
            max_history,
            persistence_dir: None,
        }
    }

    /// Create a new session manager with file persistence
    pub fn with_persistence(ttl_minutes: u64, max_history: usize, persistence_dir: &str) -> Self {
        let dir = std::path::PathBuf::from(persistence_dir);

        // Create persistence directory if it doesn't exist
        if let Err(e) = std::fs::create_dir_all(&dir) {
            tracing::warn!("Failed to create session persistence directory: {}", e);
        }

        let mut manager = Self {
            sessions: Arc::new(RwLock::new(HashMap::new())),
            ttl: Duration::from_secs(ttl_minutes * 60),
            max_history,
            persistence_dir: Some(dir),
        };

        // Load existing sessions from disk
        manager.load_all_sessions();
        manager
    }

    /// Get the path for a session file
    fn session_file_path(&self, session_id: &str) -> Option<std::path::PathBuf> {
        self.persistence_dir.as_ref().map(|dir| {
            // Sanitize session_id for filesystem (replace non-alphanumeric with _)
            let safe_id: String = session_id
                .chars()
                .map(|c| {
                    if c.is_alphanumeric() || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            dir.join(format!("{}.json", safe_id))
        })
    }

    /// Save a session to disk
    fn save_session(&self, session: &Session) {
        if let Some(path) = self.session_file_path(&session.id) {
            match serde_json::to_string_pretty(session) {
                Ok(json) => {
                    if let Err(e) = std::fs::write(&path, json) {
                        tracing::warn!("Failed to save session {}: {}", session.id, e);
                    }
                }
                Err(e) => {
                    tracing::warn!("Failed to serialize session {}: {}", session.id, e);
                }
            }
        }
    }

    /// Load a session from disk
    fn load_session(&self, path: &std::path::Path) -> Option<Session> {
        match std::fs::read_to_string(path) {
            Ok(json) => match serde_json::from_str::<Session>(&json) {
                Ok(session) => {
                    // Check if session is expired
                    if session.is_expired(self.ttl) {
                        // Delete expired session file
                        let _ = std::fs::remove_file(path);
                        None
                    } else {
                        Some(session)
                    }
                }
                Err(e) => {
                    tracing::warn!("Failed to parse session file {:?}: {}", path, e);
                    None
                }
            },
            Err(e) => {
                tracing::warn!("Failed to read session file {:?}: {}", path, e);
                None
            }
        }
    }

    /// Load all sessions from the persistence directory
    fn load_all_sessions(&mut self) {
        if let Some(ref dir) = self.persistence_dir {
            if let Ok(entries) = std::fs::read_dir(dir) {
                let mut sessions = self.sessions.write().unwrap();
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().map(|e| e == "json").unwrap_or(false) {
                        if let Some(session) = self.load_session(&path) {
                            sessions.insert(session.id.clone(), session);
                        }
                    }
                }
            }
        }
    }

    /// Delete a session file from disk
    fn delete_session_file(&self, session_id: &str) {
        if let Some(path) = self.session_file_path(session_id) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Get an existing session or create a new one
    pub fn get_or_create(&self, session_id: &str) -> Session {
        let mut sessions = self.sessions.write().unwrap();

        if let Some(session) = sessions.get_mut(session_id) {
            session.last_accessed = Utc::now();
            let session_clone = session.clone();
            // Save updated session to disk
            drop(sessions); // Release lock before I/O
            self.save_session(&session_clone);
            session_clone
        } else {
            let session = Session::new(session_id);
            sessions.insert(session_id.to_string(), session.clone());
            // Save new session to disk
            drop(sessions); // Release lock before I/O
            self.save_session(&session);
            session
        }
    }

    /// Get a session if it exists
    pub fn get(&self, session_id: &str) -> Option<Session> {
        let sessions = self.sessions.read().unwrap();
        sessions.get(session_id).cloned()
    }

    /// Update a session with an action
    pub fn update(&self, session_id: &str, action: SessionAction) {
        let session_to_save = {
            let mut sessions = self.sessions.write().unwrap();

            if let Some(session) = sessions.get_mut(session_id) {
                session.apply_action(action);
                Some(session.clone())
            } else {
                let mut session = Session::new(session_id);
                session.apply_action(action);
                sessions.insert(session_id.to_string(), session.clone());
                Some(session)
            }
        };

        // Save updated session to disk (outside the lock)
        if let Some(session) = session_to_save {
            self.save_session(&session);
        }
    }

    /// Get session context for LLM prompts
    pub fn get_context_for_llm(&self, session_id: &str) -> Option<SessionContext> {
        let sessions = self.sessions.read().unwrap();
        sessions
            .get(session_id)
            .map(|s| s.get_context_for_llm(self.max_history))
    }

    /// Get formatted context for inclusion in prompts
    pub fn format_for_prompt(&self, session_id: &str) -> Option<String> {
        let sessions = self.sessions.read().unwrap();
        sessions
            .get(session_id)
            .map(|s| s.format_for_prompt(self.max_history))
    }

    /// Clear a specific session
    pub fn clear(&self, session_id: &str) -> bool {
        let removed = {
            let mut sessions = self.sessions.write().unwrap();
            sessions.remove(session_id).is_some()
        };

        if removed {
            // Delete session file from disk
            self.delete_session_file(session_id);
        }

        removed
    }

    /// Clean up expired sessions
    pub fn cleanup(&self) -> usize {
        let mut sessions = self.sessions.write().unwrap();
        let before = sessions.len();
        sessions.retain(|_, session| !session.is_expired(self.ttl));
        before - sessions.len()
    }

    /// List all active session IDs
    pub fn list_sessions(&self) -> Vec<SessionSummary> {
        let sessions = self.sessions.read().unwrap();
        sessions
            .values()
            .map(|s| SessionSummary {
                id: s.id.clone(),
                created_at: s.created_at,
                last_accessed: s.last_accessed,
                search_count: s.search_history.len(),
                symbols_count: s.discovered_symbols.len(),
                files_count: s.relevant_files.len(),
                problem_statement: s.problem_statement.clone(),
            })
            .collect()
    }

    /// Get total session count
    pub fn session_count(&self) -> usize {
        self.sessions.read().unwrap().len()
    }
}

/// Summary info for listing sessions
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    pub created_at: DateTime<Utc>,
    pub last_accessed: DateTime<Utc>,
    pub search_count: usize,
    pub symbols_count: usize,
    pub files_count: usize,
    pub problem_statement: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_session_creation() {
        let session = Session::new("test-session");
        assert_eq!(session.id, "test-session");
        assert!(session.search_history.is_empty());
        assert!(session.discovered_symbols.is_empty());
    }

    #[test]
    fn test_session_record_search() {
        let mut session = Session::new("test");
        session.apply_action(SessionAction::RecordSearch {
            query: "find authentication".to_string(),
            tool: "search_code".to_string(),
            result_count: 5,
            findings_summary: Some("Found auth module".to_string()),
        });

        assert_eq!(session.search_history.len(), 1);
        assert_eq!(session.search_history[0].query, "find authentication");
        assert_eq!(session.search_history[0].result_count, 5);
    }

    #[test]
    fn test_session_add_symbols_and_files() {
        let mut session = Session::new("test");
        session.apply_action(SessionAction::AddSymbols(vec![
            "authenticate".to_string(),
            "AuthService".to_string(),
        ]));
        session.apply_action(SessionAction::AddFiles(vec!["src/auth.rs".to_string()]));

        assert!(session.discovered_symbols.contains("authenticate"));
        assert!(session.discovered_symbols.contains("AuthService"));
        assert!(session.relevant_files.contains("src/auth.rs"));
    }

    #[test]
    fn test_session_record_failure() {
        let mut session = Session::new("test");
        session.apply_action(SessionAction::RecordFailure {
            description: "Tried modifying config.rs".to_string(),
            reason: "Config is loaded at startup, changes don't take effect".to_string(),
            alternatives: vec!["Use environment variables".to_string()],
        });

        assert_eq!(session.failed_attempts.len(), 1);
        assert!(session.failed_attempts[0]
            .reason
            .contains("loaded at startup"));
    }

    #[test]
    fn test_session_manager_get_or_create() {
        let manager = SessionManager::new(60, 10);

        let session1 = manager.get_or_create("session-1");
        assert_eq!(session1.id, "session-1");

        manager.update(
            "session-1",
            SessionAction::AddSymbols(vec!["test_symbol".to_string()]),
        );

        let session1_again = manager.get_or_create("session-1");
        assert!(session1_again.discovered_symbols.contains("test_symbol"));
    }

    #[test]
    fn test_session_manager_clear() {
        let manager = SessionManager::new(60, 10);
        manager.get_or_create("session-1");

        assert!(manager.clear("session-1"));
        assert!(!manager.clear("session-1"));
        assert!(manager.get("session-1").is_none());
    }

    #[test]
    fn test_session_format_for_prompt() {
        let mut session = Session::new("test");
        session.apply_action(SessionAction::SetProblem(
            "Users getting 401 errors after login".to_string(),
        ));
        session.apply_action(SessionAction::AddSymbols(vec!["authenticate".to_string()]));
        session.apply_action(SessionAction::RecordSearch {
            query: "401 error handling".to_string(),
            tool: "search_code".to_string(),
            result_count: 3,
            findings_summary: None,
        });

        let prompt = session.format_for_prompt(5);
        assert!(prompt.contains("Users getting 401 errors"));
        assert!(prompt.contains("authenticate"));
        assert!(prompt.contains("401 error handling"));
    }

    #[test]
    fn test_session_expiration() {
        let session = Session::new("test");
        assert!(!session.is_expired(Duration::from_secs(3600)));
    }

    #[test]
    fn test_session_persistence() {
        use std::fs;

        // Create a temp directory for testing
        let temp_dir = std::env::temp_dir().join("indexer_session_test");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let persistence_path = temp_dir.to_string_lossy().to_string();

        // Create a session manager with persistence and add some data
        {
            let manager = SessionManager::with_persistence(60, 10, &persistence_path);
            let session = manager.get_or_create("test-persist");
            manager.update(
                &session.id,
                SessionAction::SetProblem("Test problem".to_string()),
            );
            manager.update(
                &session.id,
                SessionAction::AddSymbols(vec!["test_fn".to_string()]),
            );
        }

        // Create a new session manager and verify data is loaded
        {
            let manager = SessionManager::with_persistence(60, 10, &persistence_path);
            let session = manager.get("test-persist");
            assert!(session.is_some(), "Session should be loaded from disk");
            let session = session.unwrap();
            assert_eq!(session.problem_statement, Some("Test problem".to_string()));
            assert!(session.discovered_symbols.contains("test_fn"));
        }

        // Clean up
        let _ = fs::remove_dir_all(&temp_dir);
    }
}
