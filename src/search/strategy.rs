//! Query strategy selection for automatic query transformation
//!
//! This module determines the most appropriate query transformation based on
//! query context (logs vs code, error text vs natural language question).

use serde::{Deserialize, Serialize};

use super::query_analyzer::{QueryAnalysis, QueryIntent};

/// Query transformation strategy
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum QueryStrategy {
    /// No transformation - use query directly for semantic search
    #[default]
    None,
    /// HyDE (Hypothetical Document Embeddings) - generate hypothetical answer
    /// and use that for retrieval. Good for natural language questions.
    HyDE,
    /// Query expansion - extract and expand key terms from error text.
    /// Good for error messages, stack traces, and exception text.
    Expansion,
}

/// Context about the query source and target
#[derive(Debug, Clone, Default)]
pub struct QueryContext {
    /// The tool or command that initiated the query
    pub source: QuerySource,
    /// Type of collection being searched
    pub target: CollectionTarget,
    /// Additional hint about query type
    pub query_type: QueryType,
}

/// Source of the query
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuerySource {
    /// Basic code search command
    #[default]
    CodeSearch,
    /// Ask codebase (natural language question)
    AskCodebase,
    /// Debug issue analysis
    Debug,
    /// Log analysis
    LogAnalysis,
}

/// Target collection type
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CollectionTarget {
    /// Code index
    #[default]
    Code,
    /// Log index
    Logs,
}

/// Type of query content
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QueryType {
    /// Natural language question (e.g., "how does X work?")
    Question,
    /// Direct search term (e.g., "AuthService login")
    #[default]
    SearchTerm,
    /// Error text (stack trace, exception, error message)
    ErrorText,
    /// Bug description
    BugDescription,
}

/// Determine the best query strategy based on context
pub fn determine_strategy(query: &str, context: &QueryContext) -> QueryStrategy {
    match (context.source, context.target, context.query_type) {
        // Log search: direct search (logs contain concrete messages)
        (_, CollectionTarget::Logs, _) if context.source != QuerySource::LogAnalysis => {
            QueryStrategy::None
        }

        // Log-to-code correlation: query expansion
        (QuerySource::LogAnalysis, CollectionTarget::Code, _) => QueryStrategy::Expansion,

        // Debug with error text: query expansion
        (QuerySource::Debug, _, QueryType::ErrorText) => QueryStrategy::Expansion,

        // Debug with description: HyDE (generate hypothetical buggy code)
        (QuerySource::Debug, _, QueryType::BugDescription) => QueryStrategy::HyDE,

        // Ask codebase: HyDE for questions
        (QuerySource::AskCodebase, CollectionTarget::Code, _) => {
            if is_question(query) {
                QueryStrategy::HyDE
            } else {
                QueryStrategy::None
            }
        }

        // Code search: depends on query characteristics
        (QuerySource::CodeSearch, CollectionTarget::Code, _) => {
            if is_question(query) {
                QueryStrategy::HyDE
            } else if contains_error_patterns(query) {
                QueryStrategy::Expansion
            } else {
                QueryStrategy::None
            }
        }

        // Default: no transformation
        _ => QueryStrategy::None,
    }
}

/// Detect if query appears to be a natural language question
pub fn is_question(query: &str) -> bool {
    let query_lower = query.to_lowercase().trim().to_string();

    // Check for question words at the start
    let question_starters = [
        "how ",
        "what ",
        "where ",
        "why ",
        "when ",
        "which ",
        "who ",
        "can ",
        "could ",
        "does ",
        "do ",
        "is ",
        "are ",
        "was ",
        "were ",
        "will ",
        "would ",
        "should ",
        "explain ",
        "describe ",
        "show ",
    ];

    for starter in question_starters {
        if query_lower.starts_with(starter) {
            return true;
        }
    }

    // Check for question mark
    if query.trim().ends_with('?') {
        return true;
    }

    // Check for natural language patterns that suggest a question
    let question_patterns = [
        "how does",
        "how do",
        "how to",
        "how can",
        "how is",
        "what is",
        "what are",
        "what does",
        "what do",
        "where is",
        "where are",
        "where does",
        "where do",
        "why does",
        "why do",
        "why is",
        "why are",
        "when does",
        "when do",
        "when is",
        "when was",
    ];

    for pattern in question_patterns {
        if query_lower.contains(pattern) {
            return true;
        }
    }

    false
}

/// Detect if query contains error-like patterns
pub fn contains_error_patterns(query: &str) -> bool {
    let query_lower = query.to_lowercase();

    // Error keywords
    let error_keywords = [
        "error",
        "exception",
        "failed",
        "failure",
        "panic",
        "crash",
        "abort",
        "fatal",
        "undefined",
        "null",
        "traceback",
        "stacktrace",
        "stack trace",
    ];

    for keyword in error_keywords {
        if query_lower.contains(keyword) {
            return true;
        }
    }

    // Stack trace patterns (file:line patterns)
    if query.contains(".rs:")
        || query.contains(".py:")
        || query.contains(".js:")
        || query.contains(".ts:")
        || query.contains(".java:")
        || query.contains(".go:")
    {
        return true;
    }

    // Error code patterns (E0XXX, ERR_XXX, etc.)
    let error_code_pattern = regex::Regex::new(r"(?i)(E\d{3,}|ERR_\w+|ERRNO_\w+)").ok();
    if let Some(re) = error_code_pattern {
        if re.is_match(query) {
            return true;
        }
    }

    false
}

/// Detect query intent using keyword-based heuristics (fallback when LLM unavailable)
pub fn detect_query_intent_heuristic(query: &str) -> QueryAnalysis {
    let query_lower = query.to_lowercase();

    // Detect intent and content types based on keywords
    let (intent, content_types, expanded_terms) = if contains_error_patterns(&query_lower) {
        // Error/debugging query
        (
            QueryIntent::Debugging,
            vec!["code".to_string()],
            extract_error_terms(&query_lower),
        )
    } else if query_lower.contains("test")
        || query_lower.contains("spec")
        || query_lower.contains("coverage")
    {
        // Testing query
        (
            QueryIntent::Testing,
            vec!["test".to_string(), "code".to_string()],
            vec![],
        )
    } else if query_lower.contains("config")
        || query_lower.contains("setup")
        || query_lower.contains("install")
        || query_lower.contains("setting")
    {
        // Configuration query
        (
            QueryIntent::Configuration,
            vec!["config".to_string(), "docs".to_string()],
            vec![],
        )
    } else if query_lower.contains("how to")
        || query_lower.contains("example")
        || query_lower.contains("usage")
        || query_lower.contains("tutorial")
        || query_lower.contains("guide")
    {
        // Usage/documentation query
        (
            QueryIntent::Usage,
            vec!["code".to_string(), "docs".to_string()],
            vec![],
        )
    } else if is_question(&query_lower) {
        // Question about implementation
        (
            QueryIntent::Implementation,
            vec!["code".to_string()],
            vec![],
        )
    } else {
        // Default: implementation search
        (
            QueryIntent::Implementation,
            vec!["code".to_string()],
            vec![],
        )
    };

    QueryAnalysis {
        content_types,
        expanded_terms,
        intent,
        reasoning: "Determined by keyword heuristics".to_string(),
    }
}

/// Extract potential error-related terms from a query
fn extract_error_terms(query: &str) -> Vec<String> {
    let mut terms = Vec::new();

    // Extract function-like names (snake_case or camelCase)
    let func_pattern =
        regex::Regex::new(r"\b([a-z][a-z0-9_]*[a-z0-9]|[a-z][a-zA-Z0-9]*[a-z])\b").ok();
    if let Some(re) = func_pattern {
        for cap in re.captures_iter(query) {
            let term = cap.get(1).map(|m| m.as_str().to_string());
            if let Some(t) = term {
                if t.len() > 3 && !is_common_word(&t) {
                    terms.push(t);
                }
            }
        }
    }

    // Limit to 5 terms
    terms.truncate(5);
    terms
}

/// Check if a word is a common English word (not useful for search)
fn is_common_word(word: &str) -> bool {
    matches!(
        word.to_lowercase().as_str(),
        "error"
            | "failed"
            | "exception"
            | "null"
            | "undefined"
            | "true"
            | "false"
            | "none"
            | "some"
            | "this"
            | "that"
            | "with"
            | "from"
            | "into"
            | "have"
            | "been"
    )
}

/// Classify a query's type based on content analysis
pub fn classify_query_type(query: &str) -> QueryType {
    if is_question(query) {
        QueryType::Question
    } else if contains_error_patterns(query) {
        QueryType::ErrorText
    } else {
        QueryType::SearchTerm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_question() {
        assert!(is_question("How does authentication work?"));
        assert!(is_question("What is the purpose of this function?"));
        assert!(is_question("Where is the login handler defined?"));
        assert!(is_question("can I use this method for validation"));
        assert!(!is_question("AuthService login"));
        assert!(!is_question("handle_request error"));
    }

    #[test]
    fn test_contains_error_patterns() {
        assert!(contains_error_patterns("thread 'main' panicked at"));
        assert!(contains_error_patterns("Error: connection refused"));
        assert!(contains_error_patterns("src/main.rs:42: error"));
        assert!(contains_error_patterns("E0425 cannot find value"));
        assert!(!contains_error_patterns("authentication flow"));
        assert!(!contains_error_patterns("handle user request"));
    }

    #[test]
    fn test_determine_strategy() {
        // Ask codebase with question -> HyDE
        let ctx = QueryContext {
            source: QuerySource::AskCodebase,
            target: CollectionTarget::Code,
            query_type: QueryType::Question,
        };
        assert_eq!(
            determine_strategy("How does auth work?", &ctx),
            QueryStrategy::HyDE
        );

        // Debug with error text -> Expansion
        let ctx = QueryContext {
            source: QuerySource::Debug,
            target: CollectionTarget::Code,
            query_type: QueryType::ErrorText,
        };
        assert_eq!(
            determine_strategy("Error E0425", &ctx),
            QueryStrategy::Expansion
        );

        // Log search -> None
        let ctx = QueryContext {
            source: QuerySource::CodeSearch,
            target: CollectionTarget::Logs,
            query_type: QueryType::SearchTerm,
        };
        assert_eq!(
            determine_strategy("connection timeout", &ctx),
            QueryStrategy::None
        );
    }

    #[test]
    fn test_detect_query_intent_heuristic_implementation() {
        let analysis = detect_query_intent_heuristic("AuthService login handler");
        assert_eq!(analysis.intent, QueryIntent::Implementation);
        assert!(analysis.content_types.contains(&"code".to_string()));
    }

    #[test]
    fn test_detect_query_intent_heuristic_debugging() {
        let analysis = detect_query_intent_heuristic("Error: connection refused in auth_handler");
        assert_eq!(analysis.intent, QueryIntent::Debugging);
        assert!(analysis.content_types.contains(&"code".to_string()));
    }

    #[test]
    fn test_detect_query_intent_heuristic_testing() {
        let analysis = detect_query_intent_heuristic("test authentication flow");
        assert_eq!(analysis.intent, QueryIntent::Testing);
        assert!(analysis.content_types.contains(&"test".to_string()));
    }

    #[test]
    fn test_detect_query_intent_heuristic_configuration() {
        let analysis = detect_query_intent_heuristic("configure database connection");
        assert_eq!(analysis.intent, QueryIntent::Configuration);
        assert!(analysis.content_types.contains(&"config".to_string()));
    }

    #[test]
    fn test_detect_query_intent_heuristic_usage() {
        let analysis = detect_query_intent_heuristic("how to use the search API");
        assert_eq!(analysis.intent, QueryIntent::Usage);
        assert!(analysis.content_types.contains(&"docs".to_string()));
    }
}
