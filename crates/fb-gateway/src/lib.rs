//! The ForgeBox gateway: the Rust port of `internal/gateway` (specs 7.4.5,
//! 7.4.5.1).
//!
//! The gateway is the only ingress (`CLAUDE.md`, architecture rule 2): the
//! REST API under `/api/v1`, the WebSocket at `/api/v1/ws`, the health
//! probes, and the dashboard under `/`, all on one listener.
//!
//! - [`Server`] builds the [`axum::Router`] and runs it. It needs a [`Deps`]
//!   (stores, registry, brain, secrets, task tokens, approvals, dispatcher)
//!   and an event source for the WebSocket [`hub`].
//! - [`ports`] holds the traits the handlers depend on, so tests run without
//!   PostgreSQL; the production implementations are `fb-storage`,
//!   `fb-tasktoken`, `fb-events` and `fb-brain`.
//! - [`worker`] is the in-process task runner of the single-binary
//!   deployment (specs 14.3.2); the gateway itself never runs a task
//!   (specs 14.3.3).
//!
//! The HTTP and WebSocket contracts are those of the Go gateway because `web/`
//! is unchanged (specs 7.1.2); the deliberate differences are listed in
//! specs 7.4.5.1.

pub mod automation_yaml;
pub mod dashboard;
pub mod http;
pub mod hub;
pub mod ports;
pub mod server;
pub mod state;
pub mod worker;
pub mod ws;
pub mod yaml;

mod middleware;
mod preview;
mod routes;
mod setup_guard;

#[cfg(test)]
mod tests;

pub use dashboard::Dashboard;
pub use hub::{Hub, HubClient, HubTask};
pub use ports::{
    Accounts, BoxError, BrainApi, DispatchRequest, EventPublisher, EventSource, GitHub, LiveBrain,
    RunOptions, Store, StoreAccounts, TaskDispatcher, TaskTokenResolver, Work,
};
pub use server::{Error, Server, normalize_listen_addr};
pub use state::{AppState, Caller, Deps, Manager, SharedApp};
pub use worker::{TaskRunner, Worker, WorkerConfig};
