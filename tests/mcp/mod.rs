//! MCP Protocol Tests
//!
//! Comprehensive tests for MCP (Model Context Protocol) server compliance,
//! tool registration, request/response handling, and error cases.
//!
//! # Test Structure
//!
//! - `protocol_tests.rs`: Core protocol compliance tests
//! - `tool_tests.rs`: Individual tool validation tests
//! - `error_tests.rs`: Error handling and edge case tests
//! - `mock_client.rs`: Mock MCP client for testing

mod mock_client;
mod protocol_tests;
mod tool_tests;

pub use mock_client::{MockMcpClient, MockMcpRequest, MockMcpResponse};
