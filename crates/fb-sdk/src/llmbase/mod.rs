//! Vendor-agnostic primitives for LLM provider plugins: HTTP transport, SSE
//! parsing, streaming pumps and credential strategies.

pub mod auth;
pub mod http;
pub mod sse;
pub mod streaming;

pub use http::{HttpOptions, HttpRunner, classify_http_error};
pub use sse::{SseEvent, SseParser};
pub use streaming::{EventMapper, stream_pump};
