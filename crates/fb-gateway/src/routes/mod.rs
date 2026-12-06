//! The REST routes of `internal/gateway/server.go`, one module per resource.
//! Methods, paths, status codes, JSON shapes and error texts follow the Go
//! handlers; the differences are listed in specs 7.4.5.1.

mod agents;
mod apps;
mod auth;
mod automations;
mod brain;
mod factories;
mod github;
mod github_device;
mod health;
pub(crate) mod preview;
mod projects;
mod providers;
mod sessions;
mod tasks;
mod terminal;
mod units;
mod workbench;

use axum::Router;
use axum::routing::{any, delete, get, post};

use crate::state::AppState;
use crate::ws;

/// All API routes. Fallbacks (404, 405, the dashboard) are added by the
/// server.
pub fn api() -> Router<AppState> {
    Router::new()
        // Health.
        .route("/healthz", get(health::healthz))
        .route("/readyz", get(health::readyz))
        // WebSocket (replaces per-task SSE).
        .route("/api/v1/ws", get(ws::handle))
        // Tasks.
        .route("/api/v1/tasks", post(tasks::create).get(tasks::list))
        .route(
            "/api/v1/tasks/{id}",
            get(tasks::get_one).delete(tasks::cancel),
        )
        // Sessions.
        .route("/api/v1/sessions", get(sessions::list))
        .route("/api/v1/sessions/{id}", get(sessions::get_one))
        .route(
            "/api/v1/sessions/{id}/message",
            post(sessions::send_message),
        )
        // First-install bootstrap and login.
        .route("/api/v1/setup/status", get(auth::setup_status))
        .route("/api/v1/setup", post(auth::setup))
        .route("/api/v1/auth/login", post(auth::login))
        // Automations.
        .route(
            "/api/v1/automations",
            get(automations::list).post(automations::create),
        )
        .route(
            "/api/v1/automations/{id}",
            get(automations::get_one)
                .put(automations::update)
                .delete(automations::remove),
        )
        .route("/api/v1/automations/{id}/yaml", get(automations::yaml))
        // Apps.
        .route("/api/v1/apps", get(apps::list).post(apps::create))
        .route(
            "/api/v1/apps/{id}",
            get(apps::get_one).put(apps::update).delete(apps::remove),
        )
        // Providers and tools.
        .route(
            "/api/v1/providers",
            get(providers::list).post(providers::create),
        )
        .route("/api/v1/providers/{id}", delete(providers::remove))
        .route("/api/v1/tools", get(providers::list_tools))
        // Agents.
        .route("/api/v1/agents", get(agents::list).post(agents::create))
        .route(
            "/api/v1/agents/{id}",
            get(agents::get_one)
                .put(agents::update)
                .delete(agents::remove),
        )
        // Brain.
        .route("/api/v1/agents/{id}/brain", get(brain::get_brain))
        .route(
            "/api/v1/agents/{id}/brain/files",
            get(brain::list_files).post(brain::create_file),
        )
        .route(
            "/api/v1/agents/{id}/brain/files/{fid}",
            get(brain::get_file)
                .put(brain::update_file)
                .delete(brain::delete_file),
        )
        .route("/api/v1/agents/{id}/brain/graph", get(brain::get_graph))
        .route("/api/v1/agents/{id}/brain/search", post(brain::search))
        .route("/api/v1/agents/{id}/brain/dreams", get(brain::list_dreams))
        .route(
            "/api/v1/agents/{id}/brain/dreams/{did}",
            get(brain::get_dream),
        )
        .route(
            "/api/v1/agents/{id}/brain/dreams/{did}/approve",
            post(brain::approve_dream),
        )
        .route(
            "/api/v1/agents/{id}/brain/dreams/{did}/reject",
            post(brain::reject_dream),
        )
        .route(
            "/api/v1/projects",
            get(projects::list).post(projects::create),
        )
        .route("/api/v1/projects/{id}", delete(projects::remove))
        .route("/api/v1/units", get(units::list).post(units::create))
        .route("/api/v1/units/{id}", get(units::get_one).put(units::update))
        .route("/api/v1/units/{id}/take", post(units::take))
        .route("/api/v1/units/{id}/send", post(units::send))
        .route("/api/v1/units/{id}/reject", post(units::reject))
        .route(
            "/api/v1/units/{id}/session",
            get(workbench::get_one)
                .post(workbench::start)
                .delete(workbench::stop),
        )
        .route(
            "/api/v1/workbench/sessions/{id}/terminal",
            get(terminal::handle),
        )
        .route(
            "/api/v1/workbench/sessions/{id}/preview",
            any(preview::root),
        )
        .route(
            "/api/v1/workbench/sessions/{id}/preview/",
            any(preview::root),
        )
        .route(
            "/api/v1/workbench/sessions/{id}/preview/{*rest}",
            any(preview::nested),
        )
        .route(
            "/api/v1/factories",
            get(factories::list).post(factories::create),
        )
        .route(
            "/api/v1/factories/{id}",
            get(factories::get_one).delete(factories::remove),
        )
        .route(
            "/api/v1/github/apps",
            get(github::list).post(github::create),
        )
        .route("/api/v1/github/apps/{id}", delete(github::remove))
        .route("/api/v1/github/repositories", get(github::repositories))
        .route("/api/v1/github/shared", get(github_device::shared_status))
        .route("/api/v1/github/device", post(github_device::start))
        .route("/api/v1/github/device/poll", post(github_device::poll))
        .route("/api/v1/github/connections", get(github_device::list))
        .route(
            "/api/v1/github/connections/{id}",
            delete(github_device::remove),
        )
}

/// Helper for the `{"status": ...}`-style bodies; keys are sorted like Go's
/// map encoding.
pub(crate) fn status_body(pairs: &[(&str, &str)]) -> serde_json::Value {
    let map: std::collections::BTreeMap<&str, &str> = pairs.iter().copied().collect();
    serde_json::to_value(map).unwrap_or(serde_json::Value::Null)
}
