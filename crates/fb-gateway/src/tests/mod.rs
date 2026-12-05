//! White-box tests of the gateway: handlers through `tower::ServiceExt`
//! against in-memory fakes, WebSocket tests over a real socket, and the YAML
//! output compared with golden files produced by the Go implementation.

mod fakes;
mod rest;
mod ws_tests;
mod yaml_golden;
