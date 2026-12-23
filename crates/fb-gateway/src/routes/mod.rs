mod agents;
mod apps;
mod auth;
mod automations;
mod claude;
mod commands;
mod doctor;
mod factories;
mod github;
mod github_device;
mod health;
pub(crate) mod preview;
mod projects;
mod providers;
mod sessions;
mod skills;
mod tasks;
mod terminal;
mod units;
mod workbench;

use axum::Router;
use axum::routing::{any, delete, get, post, put};

use crate::state::AppState;
use crate::ws;

pub fn api() -> Router<AppState> {
    Router::new()
        .route("/healthz", get(health::healthz))
        .route("/readyz", get(health::readyz))
        .route("/api/v1/ws", get(ws::handle))
        .route("/api/v1/tasks", post(tasks::create).get(tasks::list))
        .route(
            "/api/v1/tasks/{id}",
            get(tasks::get_one).delete(tasks::cancel),
        )
        .route("/api/v1/sessions", get(sessions::list))
        .route("/api/v1/sessions/{id}", get(sessions::get_one))
        .route(
            "/api/v1/sessions/{id}/message",
            post(sessions::send_message),
        )
        .route("/api/v1/setup/status", get(auth::setup_status))
        .route("/api/v1/setup/verify", post(auth::setup_verify))
        .route("/api/v1/setup", post(auth::setup))
        .route("/api/v1/auth/login", post(auth::login))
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
        .route("/api/v1/apps", get(apps::list).post(apps::create))
        .route(
            "/api/v1/apps/{id}",
            get(apps::get_one).put(apps::update).delete(apps::remove),
        )
        .route(
            "/api/v1/providers",
            get(providers::list).post(providers::create),
        )
        .route("/api/v1/providers/{id}", delete(providers::remove))
        .route("/api/v1/tools", get(providers::list_tools))
        .route("/api/v1/agents", get(agents::list).post(agents::create))
        .route(
            "/api/v1/agents/{id}",
            get(agents::get_one)
                .put(agents::update)
                .delete(agents::remove),
        )
        .route(
            "/api/v1/projects",
            get(projects::list).post(projects::create),
        )
        .route("/api/v1/projects/{id}", delete(projects::remove))
        .route(
            "/api/v1/projects/{id}/commands",
            get(commands::list).post(commands::add),
        )
        .route(
            "/api/v1/projects/{id}/commands/{command}",
            put(commands::revise).delete(commands::remove),
        )
        .route(
            "/api/v1/workbench/claude/sign-in",
            get(claude::status).post(claude::start),
        )
        .route(
            "/api/v1/workbench/claude/sign-in/code",
            post(claude::finish),
        )
        .route(
            "/api/v1/workbench/claude/token",
            put(claude::paste).delete(claude::disconnect),
        )
        .route("/api/v1/units", get(units::list).post(units::create))
        .route(
            "/api/v1/units/{id}",
            get(units::get_one)
                .put(units::update)
                .delete(workbench::delete),
        )
        .route("/api/v1/units/{id}/take", post(units::take))
        .route("/api/v1/units/{id}/send", post(units::send))
        .route("/api/v1/units/{id}/relaunch", post(units::relaunch))
        .route("/api/v1/units/{id}/cancel", post(units::cancel))
        .route("/api/v1/units/{id}/continue", post(units::resume_chain))
        .route("/api/v1/units/{id}/pause", post(units::pause))
        .route("/api/v1/units/{id}/resume", post(units::resume))
        .route("/api/v1/units/{id}/reject", post(units::reject))
        .route("/api/v1/units/{id}/journal", get(units::journal))
        .route(
            "/api/v1/units/{id}/diagnoses",
            get(doctor::list).post(doctor::create),
        )
        .route("/api/v1/doctor/providers", get(doctor::providers))
        .route("/api/v1/units/{id}/runs", get(units::runs))
        .route(
            "/api/v1/units/{id}/runs/{run_id}/replay",
            post(units::replay),
        )
        .route("/api/v1/units/{id}/attachments", get(units::attachments))
        .route(
            "/api/v1/units/{id}/attachments/{attachment_id}",
            get(units::attachment),
        )
        .route(
            "/api/v1/factories/{id}/entries/{entry_id}/requests",
            post(units::receive),
        )
        .route(
            "/api/v1/units/{id}/session",
            get(workbench::get_one)
                .post(workbench::start)
                .delete(workbench::stop),
        )
        .route("/api/v1/units/{id}/preview", post(workbench::preview))
        .route(
            "/api/v1/units/{id}/session/terminals",
            get(workbench::terminals).post(workbench::open_terminal),
        )
        .route(
            "/api/v1/units/{id}/session/terminals/{terminal}",
            delete(workbench::close_terminal),
        )
        .route(
            "/api/v1/units/{id}/session/commands/{command}/run",
            post(commands::run),
        )
        .route(
            "/api/v1/workbench/sessions/{id}/terminals/{terminal}",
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
        .route("/api/v1/harnesses", get(factories::harnesses))
        .route(
            "/api/v1/factories",
            get(factories::list).post(factories::create),
        )
        .route(
            "/api/v1/factories/{id}",
            get(factories::get_one)
                .put(factories::revise)
                .delete(factories::remove),
        )
        .route(
            "/api/v1/factories/{id}/lines/{automation_id}/skills",
            put(skills::set_line_skills),
        )
        .route("/api/v1/skills", get(skills::list).post(skills::create))
        .route(
            "/api/v1/skills/{id}",
            get(skills::get_one)
                .put(skills::update)
                .delete(skills::remove),
        )
        .route("/api/v1/skills/{id}/share", post(skills::share))
        .route("/api/v1/skills/{id}/unshare", post(skills::unshare))
        .route(
            "/api/v1/units/{id}/skills",
            get(skills::unit_skills).put(skills::set_unit_skills),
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

pub(crate) fn status_body(pairs: &[(&str, &str)]) -> serde_json::Value {
    let sorted: std::collections::BTreeMap<&str, &str> = pairs.iter().copied().collect();
    serde_json::Value::Object(
        sorted
            .into_iter()
            .map(|(key, value)| (key.to_owned(), serde_json::Value::from(value)))
            .collect(),
    )
}
