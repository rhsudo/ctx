//! MCP (Model Context Protocol) server for ctx
//!
//! This module provides core MCP tools for code search and file access.
//! For additional tools, use the domain-specific MCP servers.

mod server;

pub use server::McpServer;
