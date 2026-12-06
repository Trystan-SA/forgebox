//! White-box tests of the gateway: handlers through `tower::ServiceExt`
//! against in-memory fakes, WebSocket tests over a real socket, and the YAML
//! output compared with golden files produced by the Go implementation.

mod accounts;
mod fakes;
mod github;
mod github_shared;
mod rest;
mod work;
mod workbench;
mod ws_tests;
mod yaml_golden;
