//! Session Memory Testing Guide
//!
//! This example documents how to manually test the Session Memory feature (Phase 5)
//! with a real MCP client like Claude Desktop.
//!
//! # Overview
//!
//! The session feature tracks context across multiple MCP tool calls, enabling:
//! - Tracking what was searched and discovered
//! - Recording what approaches were tried and what failed
//! - Maintaining context for complex debugging sessions
//! - Boosting search results based on session history
//!
//! # Setup
//!
//! 1. Build and install the indexer:
//!    ```bash
//!    cargo build --release
//!    ```
//!
//! 2. Configure Claude Desktop to use the indexer MCP server.
//!    Add to your Claude Desktop config (`~/Library/Application Support/Claude/claude_desktop_config.json`):
//!    ```json
//!    {
//!      "mcpServers": {
//!        "indexer": {
//!          "command": "/path/to/indexer",
//!          "args": ["mcp"]
//!        }
//!      }
//!    }
//!    ```
//!
//! 3. Index your codebase first:
//!    ```bash
//!    indexer index /path/to/your/project
//!    ```
//!
//! # Test Scenarios
//!
//! ## Scenario 1: Basic Session Creation and Tracking
//!
//! In Claude Desktop, ask:
//!
//! 1. "Create a session for debugging the authentication flow"
//!    - Expected: `set_session_problem` tool is called
//!    - Verify: Session is created with a problem statement
//!
//! 2. "Search for login-related code" (include session_id from step 1)
//!    - Expected: `search_code` with session_id parameter
//!    - Verify: Search is recorded in session history
//!
//! 3. "Get the session summary"
//!    - Expected: `get_session_summary` returns search history
//!    - Verify: Previous search appears in history
//!
//! ## Scenario 2: Recording Attempts and Failures
//!
//! 1. Create a debugging session:
//!    "I'm debugging why user tokens expire too quickly"
//!
//! 2. Record an attempt:
//!    "Record that I tried increasing the token TTL but it didn't help"
//!    - Expected: `record_attempt` tool is called with worked=false
//!
//! 3. Add an insight:
//!    "Add insight: The issue might be timezone-related"
//!    - Expected: `add_session_insight` tool is called
//!
//! 4. Get summary to verify:
//!    "Show me what we've tried so far"
//!    - Expected: Summary shows the failed attempt and insight
//!
//! ## Scenario 3: Session-Aware Search Boosting
//!
//! 1. Create session and search for "authentication"
//! 2. Search again for "token validation"
//!    - Expected: Files from first search get boosted scores
//!    - Verify: Related files appear higher in results
//!
//! 3. Use `focus_session_files: true` parameter:
//!    "Search only in files we've already looked at"
//!    - Expected: Results filtered to session's relevant_files
//!
//! ## Scenario 4: LLM Context Integration
//!
//! 1. Create a session with problem statement
//! 2. Use `ask_codebase` with the session_id:
//!    "Based on our debugging session, what could cause the auth issue?"
//!    - Expected: LLM response includes awareness of session context
//!    - Verify: Response references previous searches/attempts
//!
//! 3. Use `debug_issue` with session_id:
//!    - Expected: Debug analysis includes session history in context
//!
//! ## Scenario 5: Session Persistence (CLI)
//!
//! Test session persistence across CLI invocations:
//!
//! ```bash
//! # Create a session
//! indexer session create "Investigating memory leak"
//!
//! # List sessions
//! indexer session list
//!
//! # Add insight
//! indexer session insight <session_id> "Leak occurs after 1000 requests"
//!
//! # Show session details
//! indexer session show <session_id>
//!
//! # Use session with ask command
//! indexer ask "What causes memory leaks?" --session <session_id>
//!
//! # Clear session when done
//! indexer session clear <session_id>
//! ```
//!
//! ## Scenario 6: Multi-Session Management
//!
//! 1. Create multiple sessions for different issues
//! 2. Use `list_sessions` to see all active sessions
//! 3. Switch between sessions using different session_ids
//! 4. Verify each session maintains independent context
//!
//! # MCP Tools Reference
//!
//! ## Session Management Tools
//!
//! | Tool | Parameters | Description |
//! |------|------------|-------------|
//! | `set_session_problem` | session_id, problem | Set the problem being investigated |
//! | `get_session_summary` | session_id | Get full session context |
//! | `record_attempt` | session_id, description, worked | Record what was tried |
//! | `add_session_insight` | session_id, insight | Add a key insight |
//! | `clear_session` | session_id | Reset session state |
//! | `list_sessions` | (none) | List all active sessions |
//!
//! ## Session-Enabled Tools
//!
//! These tools accept an optional `session_id` parameter:
//!
//! - `search_code` - Tracks searches, boosts results from relevant files
//! - `get_file` - Tracks file access
//! - `find_symbol` - Tracks symbol discoveries
//! - `ask_codebase` - Includes session context in LLM prompt
//! - `debug_issue` - Includes session context in debug analysis
//!
//! # Expected Behaviors
//!
//! ## Score Boosting
//!
//! When session_id is provided to search_code:
//! - Results from files in `relevant_files` get 15% score boost
//! - Results containing symbols from `discovered_symbols` get 5% boost per symbol
//!
//! ## Focus Mode
//!
//! When `focus_session_files: true` is set:
//! - Only returns results from files already in the session
//! - Useful for drilling down into known relevant code
//!
//! ## LLM Context
//!
//! Session context passed to LLM includes:
//! - Problem statement
//! - Search history (last N searches)
//! - Discovered symbols
//! - Relevant files
//! - Tried approaches with outcomes
//! - Key insights
//!
//! # Verification Checklist
//!
//! - [ ] Sessions can be created via MCP tools
//! - [ ] Sessions can be created via CLI
//! - [ ] Search history is tracked in sessions
//! - [ ] Symbols are auto-discovered and tracked
//! - [ ] Files are auto-tracked as relevant
//! - [ ] Attempts can be recorded with success/failure
//! - [ ] Insights can be added to sessions
//! - [ ] Session summary returns complete context
//! - [ ] Search results are boosted based on session
//! - [ ] focus_session_files filters results correctly
//! - [ ] ask_codebase includes session context
//! - [ ] debug_issue includes session context
//! - [ ] CLI session commands work correctly
//! - [ ] Sessions persist across CLI invocations
//! - [ ] Sessions can be cleared/reset
//! - [ ] Multiple sessions can coexist
//! - [ ] Session TTL expiration works (default: 60 minutes)

fn main() {
    println!("This is a documentation-only example.");
    println!("See the module documentation for session testing instructions.");
    println!();
    println!("Quick CLI test:");
    println!("  indexer session create \"Test session\"");
    println!("  indexer session list");
}
