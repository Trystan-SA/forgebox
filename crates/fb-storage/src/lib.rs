//! PostgreSQL storage for ForgeBox: the Rust port of
//! `internal/storage/postgres` (specs 2.0.0, 7.4.3).
//!
//! # Repository traits
//!
//! The repository traits are the ones of `fb-sdk`, re-exported here so
//! consumers (and their mocks) depend on traits, not on [`PgStore`]:
//! [`TaskStore`], [`SessionStore`], [`AuditStore`], [`UserStore`],
//! [`AutomationStore`], [`AppStore`], [`ProviderStore`], [`AgentStore`]
//! (together [`StoragePlugin`]) and [`BrainStore`]. [`PgStore`] implements all
//! of them on one connection pool.
//!
//! # Schema
//!
//! The schema is the Go one, statement for statement ([`MIGRATIONS`]), and
//! `ProviderRecord::config_encrypted` is stored exactly as given, so values
//! sealed by `fb-crypto` (or by the Go code) round-trip untouched.
//!
//! # Queue, claim and journal
//!
//! [`TaskQueue`], [`JournalStore`] and [`ApprovalStore`] are the storage side
//! of the engine (specs 14.3.3, 15.0.0, 14.3.5). [`PgStore`] implements them.
//! The journal is append-only: no trait method edits or deletes a step.
//!
//! # Not found
//!
//! Getters return `fb_sdk::Error::NotFound` for a missing row. Updates and
//! deletes of a missing row succeed without effect, as in Go.

mod brain;
mod codec;
mod content;
mod core;
mod error;
mod github;
mod github_pg;
mod journal;
mod journal_pg;
mod migrate;
mod project;
mod project_pg;
mod rows;
mod sign_in;
mod sign_in_pg;
mod store;
mod work;
mod work_pg;
pub mod workbench;
mod workbench_pg;

pub use error::{Error, Result};
pub use github::{GitHubApp, GitHubAppStore, GitHubConnection, GitHubConnectionStore};
#[cfg(feature = "mocks")]
pub use github::{MockGitHubAppStore, MockGitHubConnectionStore};
pub use journal::{
    ApprovalRecord, ApprovalStatus, ApprovalStore, CAUSE_WORKER_LOST, Finish, JournalStore,
    NewApproval, NewStep, StepRecord, StepStatus, StepType, TaskQueue,
};
#[cfg(feature = "mocks")]
pub use journal::{MockApprovalStore, MockJournalStore, MockTaskQueue};
pub use migrate::MIGRATIONS;
#[cfg(feature = "mocks")]
pub use project::MockProjectStore;
pub use project::{Addition, Project, ProjectStore, Repository, RepositoryError};
#[cfg(feature = "mocks")]
pub use sign_in::MockSignInStore;
pub use sign_in::{SignIn, SignInStore};
pub use store::{MAX_CONNECTION_LIFETIME, MAX_CONNECTIONS, MIN_CONNECTIONS, PgStore};
pub use work::{
    Direction, Edit, Factory, FactoryStore, Handoff, Line, Move, Place, Removal, Unit, UnitFilter,
    UnitState, UnitStore,
};
#[cfg(feature = "mocks")]
pub use work::{MockFactoryStore, MockUnitStore};

pub use fb_sdk::{
    AgentStore, AppStore, AuditStore, AutomationStore, BrainStore, ProviderStore, SessionStore,
    StoragePlugin, TaskStore, UserStore,
};
