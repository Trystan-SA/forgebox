//! In-VM agent: executes the tools an LLM requests inside a Firecracker microVM.
//!
//! - [`agent`] implements the host/agent wire protocol and the request loop.
//! - [`tools`] holds the [`tools::Tool`] trait, the [`tools::Registry`] and every tool.
//! - [`mcp`] is the (stub) Model Context Protocol client.

pub mod agent;
pub mod mcp;
pub mod tools;
