use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use chrono::Utc;
use fb_engine::workbench::{StartError, StopError};
use fb_storage::workbench::Session;
use fb_workbench::Agent;
use serde::{Deserialize, Serialize};

use super::units::visible_unit;
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::ports::WorkbenchApi;
use crate::preview;
use crate::state::{AppState, Caller};

const UNAVAILABLE: &str = "workbench is not available";
const NO_SESSION: &str = "no session on this unit of work";
const NOT_ON_WORKBENCH: &str = "unit of work is not on your workbench";

#[derive(Debug, Default, Deserialize)]
struct StartBody {
    #[serde(default, deserialize_with = "nullable")]
    agent: String,
}

#[derive(Serialize)]
struct Body<'a> {
    #[serde(flatten)]
    session: &'a Session,
    preview_url: String,
}

fn workbench(state: &AppState) -> Result<&Arc<dyn WorkbenchApi>, ApiError> {
    state
        .deps
        .workbench
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, UNAVAILABLE))
}

fn preview_url(state: &AppState, caller: &Caller, session: &Session) -> String {
    if !session.preview_ready() {
        return String::new();
    }
    let Some(secret) = &state.deps.secret_box else {
        return String::new();
    };
    match preview::seal(
        secret,
        &session.id,
        &caller.user_id,
        preview::token_ttl(),
        Utc::now(),
    ) {
        Ok(token) => format!("{}/~{token}/", preview::path(&session.id)),
        Err(err) => {
            tracing::error!(
                session_id = %session.id,
                error = %crate::http::cause(&err),
                "preview_url left empty: the preview token cannot be sealed"
            );
            String::new()
        }
    }
}

fn render(state: &AppState, caller: &Caller, status: StatusCode, session: &Session) -> Response {
    let body = Body {
        session,
        preview_url: preview_url(state, caller, session),
    };
    json_response(status, &body)
}

pub(super) async fn start(
    State(state): State<AppState>,
    caller: Caller,
    Path(unit_id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let api = workbench(&state)?;
    let unit = visible_unit(&state, &caller, &unit_id).await?;
    if !unit.on_workbench_of(&caller.user_id) {
        return Err(ApiError::conflict(NOT_ON_WORKBENCH));
    }
    let request: StartBody = if body.iter().all(u8::is_ascii_whitespace) {
        StartBody::default()
    } else {
        decode_body(&body)?
    };
    let agent = if request.agent.is_empty() {
        Agent::Copilot
    } else {
        request
            .agent
            .parse()
            .map_err(|err| ApiError::bad_request(format!("agent must be copilot ({err})")))?
    };
    match api.start(&unit_id, &caller.user_id, agent).await {
        Ok(session) => Ok(render(&state, &caller, StatusCode::CREATED, &session)),
        Err(StartError::NoUnit) => Err(ApiError::not_found("unit of work not found")),
        Err(StartError::NotOnWorkbench) => Err(ApiError::conflict(NOT_ON_WORKBENCH)),
        Err(StartError::NoConnection(agent)) => {
            Err(ApiError::conflict(format!("no {agent} connection")))
        }
        Err(StartError::Active(_)) => Err(ApiError::conflict("a session is already active")),
        Err(err) => Err(ApiError::internal("failed to start the session", &err)),
    }
}

pub(super) async fn get_one(
    State(state): State<AppState>,
    caller: Caller,
    Path(unit_id): Path<String>,
) -> ApiResult {
    let api = workbench(&state)?;
    visible_unit(&state, &caller, &unit_id).await?;
    match api.session_of_unit(&unit_id).await {
        Ok(Some(session)) => Ok(render(&state, &caller, StatusCode::OK, &session)),
        Ok(None) => Err(ApiError::not_found(NO_SESSION)),
        Err(err) => Err(ApiError::internal("failed to get the session", &err)),
    }
}

pub(super) async fn stop(
    State(state): State<AppState>,
    caller: Caller,
    Path(unit_id): Path<String>,
) -> ApiResult {
    let api = workbench(&state)?;
    visible_unit(&state, &caller, &unit_id).await?;
    match api.stop(&unit_id, &caller.user_id).await {
        Ok(session) => Ok(render(&state, &caller, StatusCode::OK, &session)),
        Err(StopError::NoUnit) => Err(ApiError::not_found("unit of work not found")),
        Err(StopError::NoActive) => Err(ApiError::conflict("no active session")),
        Err(err) => Err(ApiError::internal("failed to stop the session", &err)),
    }
}
