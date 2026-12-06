//! The task-execution engine: the Rust port of `internal/engine` (specs
//! 7.4.4, 7.4.4.1).
//!
//! It does not reproduce the Go in-memory loop (specs 7.2.5). A worker claims
//! a task from the PostgreSQL queue ([`Engine::run_next`]), runs the LLM
//! tool-call loop, and commits every step to the journal of specs 15.0.0
//! before moving on; a run that lost its worker continues from its last
//! committed step on any worker. Destructive tool calls wait for a human
//! decision stored in PostgreSQL ([`Approvals`]), answerable from any gateway
//! replica (specs 14.3.5).
//!
//! `internal/mcp` is not ported here: its 28-line stub lives in
//! `fb_agent::mcp` (specs 7.3.1).

mod approvals;
mod engine;
#[cfg(test)]
mod engine_tests;
mod error;
mod events;
mod journal;
mod ports;
pub mod terminals;
pub mod workbench;

pub use approvals::{Approvals, DEFAULT_POLL_INTERVAL, DEFAULT_TIMEOUT, Decision};
pub use engine::{Config, Engine, RunReport, Settings, TaskOptions};
pub use error::{Error, Result};
pub use events::{Cost, Event, EventType};
pub use ports::{Sandbox, SandboxError, TaskTokens};
