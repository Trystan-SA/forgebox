use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use chrono::Utc;
use fb_engine::terminals::{AttachError, Info, Offered};
use fb_engine::workbench::{DeleteError, StartError, StopError};
use fb_storage::Unit;
use fb_storage::workbench::Session;
use fb_workbench::{Agent, Kind, State as SessionState};
use serde::{Deserialize, Serialize};

use super::units::visible_unit;
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::ports::WorkbenchApi;
use crate::preview;
use crate::state::{AppState, Caller, SignedIn};

const UNAVAILABLE: &str = "workbench is not available";
const NO_SESSION: &str = "no session on this unit of work";
pub(super) const NOT_READY: &str = "the session is not ready";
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
    log: String,
}

pub(super) fn workbench(state: &AppState) -> Result<&Arc<dyn WorkbenchApi>, ApiError> {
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

fn render(
    state: &AppState,
    caller: &Caller,
    status: StatusCode,
    session: &Session,
    log: String,
) -> Response {
    let body = Body {
        session,
        preview_url: preview_url(state, caller, session),
        log,
    };
    json_response(status, &body)
}

pub(super) async fn start(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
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
        Ok(session) => Ok(render(
            &state,
            &caller,
            StatusCode::CREATED,
            &session,
            String::new(),
        )),
        Err(StartError::NoUnit) => Err(ApiError::not_found("unit of work not found")),
        Err(StartError::NotOnWorkbench) => Err(ApiError::conflict(NOT_ON_WORKBENCH)),
        Err(err @ StartError::NoConnection(_)) => Err(ApiError::conflict(err.to_string())),
        Err(StartError::Active(_)) => Err(ApiError::conflict("a session is already active")),
        Err(err) => Err(ApiError::internal("failed to start the session", &err)),
    }
}

pub(super) async fn preview(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(unit_id): Path<String>,
) -> ApiResult {
    let api = workbench(&state)?;
    visible_unit(&state, &caller, &unit_id).await?;
    match api.preview(&unit_id, &caller.user_id).await {
        Ok(session) => Ok(render(
            &state,
            &caller,
            StatusCode::CREATED,
            &session,
            String::new(),
        )),
        Err(StartError::NoUnit) => Err(ApiError::not_found("unit of work not found")),
        Err(StartError::Active(_)) => Err(ApiError::conflict("a session is already active")),
        Err(
            err @ (StartError::NotInFactory | StartError::NoChanges | StartError::NoConnection(_)),
        ) => Err(ApiError::conflict(err.to_string())),
        Err(err) => Err(ApiError::internal("failed to start the preview", &err)),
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
        Ok(Some(session)) => {
            let log = if session.state.step().is_some() {
                api.boot_log(&session.id)
            } else {
                String::new()
            };
            Ok(render(&state, &caller, StatusCode::OK, &session, log))
        }
        Ok(None) => Err(ApiError::not_found(NO_SESSION)),
        Err(err) => Err(ApiError::internal("failed to get the session", &err)),
    }
}

pub(super) async fn stop(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(unit_id): Path<String>,
) -> ApiResult {
    let api = workbench(&state)?;
    visible_unit(&state, &caller, &unit_id).await?;
    match api.stop(&unit_id, &caller.user_id).await {
        Ok(session) => Ok(render(
            &state,
            &caller,
            StatusCode::OK,
            &session,
            String::new(),
        )),
        Err(StopError::NoUnit) => Err(ApiError::not_found("unit of work not found")),
        Err(StopError::NoActive) => Err(ApiError::conflict("no active session")),
        Err(err) => Err(ApiError::internal("failed to stop the session", &err)),
    }
}

pub(super) async fn delete(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(unit_id): Path<String>,
) -> ApiResult {
    let api = workbench(&state)?;
    visible_unit(&state, &caller, &unit_id).await?;
    match api.delete(&unit_id, &caller.user_id).await {
        Ok(()) => Ok(json_response(
            StatusCode::OK,
            &super::status_body(&[("status", "deleted")]),
        )),
        Err(DeleteError::NoUnit) => Err(ApiError::not_found("unit of work not found")),
        Err(DeleteError::NotOnWorkbench) => Err(ApiError::conflict(NOT_ON_WORKBENCH)),
        Err(err @ DeleteError::SandboxHeld) => Err(ApiError::conflict(err.to_string())),
        Err(err) => Err(ApiError::internal("failed to delete the worker", &err)),
    }
}

#[derive(Debug, Default, Deserialize)]
struct OpenBody {
    #[serde(default, deserialize_with = "nullable")]
    kind: String,
}

#[derive(Serialize)]
struct TerminalList {
    terminals: Vec<Info>,
    kinds: Vec<Offered>,
}

pub(super) async fn offered(
    api: &Arc<dyn WorkbenchApi>,
    session: &Session,
) -> Result<Vec<Offered>, ApiError> {
    api.offered(session)
        .await
        .map_err(|err| ApiError::internal("failed to read the kinds of terminal", &err))
}

pub(super) async fn ready_session(
    state: &AppState,
    caller: &Caller,
    unit_id: &str,
) -> Result<(Arc<dyn WorkbenchApi>, Unit, Session), ApiError> {
    let api = Arc::clone(workbench(state)?);
    let unit = visible_unit(state, caller, unit_id).await?;
    if !unit.on_workbench_of(&caller.user_id) {
        return Err(ApiError::conflict(NOT_ON_WORKBENCH));
    }
    let session = api
        .session_of_unit(unit_id)
        .await
        .map_err(|err| ApiError::internal("failed to get the session", &err))?
        .ok_or_else(|| ApiError::not_found(NO_SESSION))?;
    if session.state != SessionState::Ready {
        return Err(ApiError::conflict(NOT_READY));
    }
    Ok((api, unit, session))
}

pub(super) async fn terminals(
    State(state): State<AppState>,
    caller: Caller,
    Path(unit_id): Path<String>,
) -> ApiResult {
    let (api, _, session) = ready_session(&state, &caller, &unit_id).await?;
    let list = TerminalList {
        terminals: api.terminals(&session.id).await,
        kinds: offered(&api, &session).await?,
    };
    Ok(json_response(StatusCode::OK, &list))
}

pub(super) async fn open_terminal(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(unit_id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let (api, _, session) = ready_session(&state, &caller, &unit_id).await?;
    let request: OpenBody = if body.iter().all(u8::is_ascii_whitespace) {
        OpenBody::default()
    } else {
        decode_body(&body)?
    };
    let offered = offered(&api, &session).await?;
    let kind = if request.kind.is_empty() {
        Kind::Agent(session.agent)
    } else {
        request.kind.parse().map_err(|err| {
            ApiError::bad_request(format!("kind must be one of the kinds offered ({err})"))
        })?
    };
    if !offered.iter().any(|o| o.kind == kind) {
        let names: Vec<_> = offered.iter().map(|o| o.kind.as_str()).collect();
        return Err(ApiError::bad_request(format!(
            "kind must be one of {}",
            names.join(", ")
        )));
    }
    match api.open_terminal(&session, kind).await {
        Ok(info) => Ok(json_response(StatusCode::CREATED, &info)),
        Err(AttachError::NotAvailable) => Err(ApiError::conflict(NOT_READY)),
        Err(AttachError::NoConnection) => Err(ApiError::conflict(
            StartError::NoConnection(session.agent).to_string(),
        )),
        Err(err) => Err(ApiError::internal("failed to open the terminal", &err)),
    }
}

pub(super) async fn close_terminal(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path((unit_id, terminal_id)): Path<(String, String)>,
) -> ApiResult {
    let (api, _, session) = ready_session(&state, &caller, &unit_id).await?;
    if api.close_terminal(&session.id, &terminal_id).await {
        Ok(json_response(
            StatusCode::OK,
            &super::status_body(&[("status", "deleted")]),
        ))
    } else {
        Err(ApiError::not_found("terminal not found"))
    }
}
