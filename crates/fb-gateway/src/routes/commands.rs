use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::Utc;
use fb_engine::terminals::AttachError;
use fb_engine::workbench::StartError;
use fb_storage::{Kept, ProjectCommand, Removal};
use fb_workbench::Command;
use serde::Deserialize;

use super::workbench::{NOT_READY, offered, ready_session};
use super::{projects, status_body};
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::state::{AppState, SignedIn};

const NOT_FOUND: &str = "command not found";
const NAME_USED: &str = "a command with this name already exists";

#[derive(Debug, Default, Deserialize)]
struct Request {
    #[serde(default, deserialize_with = "nullable")]
    name: String,
    #[serde(default, deserialize_with = "nullable")]
    kind: String,
    #[serde(default, deserialize_with = "nullable")]
    text: String,
}

fn command_of(body: &Bytes) -> Result<Command, ApiError> {
    let request: Request = decode_body(body)?;
    Command::parse(&request.name, &request.kind, &request.text)
        .map_err(|err| ApiError::bad_request(err.to_string()))
}

fn kept(outcome: Kept, status: StatusCode) -> ApiResult {
    match outcome {
        Kept::Kept(command) => Ok(json_response(status, &command)),
        Kept::NameTaken => Err(ApiError::conflict(NAME_USED)),
        Kept::Missing => Err(ApiError::not_found(NOT_FOUND)),
    }
}

pub(super) async fn list(
    State(state): State<AppState>,
    _person: SignedIn,
    Path(project_id): Path<String>,
) -> ApiResult {
    let project = projects::known(&state, &project_id).await?;
    match state.deps.work.list_commands(&project.id).await {
        Ok(commands) => Ok(json_response(StatusCode::OK, &commands)),
        Err(err) => Err(ApiError::internal("failed to list commands", &err)),
    }
}

pub(super) async fn add(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(project_id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let project = projects::known(&state, &project_id).await?;
    let now = Utc::now();
    let new = ProjectCommand {
        id: uuid::Uuid::new_v4().to_string(),
        project_id: project.id,
        command: command_of(&body)?,
        created_by: caller.user_id,
        created_at: now,
        updated_at: now,
    };
    match state.deps.work.add_command(&new).await {
        Ok(Kept::Missing) => Err(ApiError::not_found(projects::NOT_FOUND)),
        Ok(outcome) => kept(outcome, StatusCode::CREATED),
        Err(err) => Err(ApiError::internal("failed to add the command", &err)),
    }
}

pub(super) async fn revise(
    State(state): State<AppState>,
    _person: SignedIn,
    Path((project_id, id)): Path<(String, String)>,
    body: Bytes,
) -> ApiResult {
    let project = projects::known(&state, &project_id).await?;
    let revised = command_of(&body)?;
    match state
        .deps
        .work
        .revise_command(&project.id, &id, &revised)
        .await
    {
        Ok(outcome) => kept(outcome, StatusCode::OK),
        Err(err) => Err(ApiError::internal("failed to revise the command", &err)),
    }
}

pub(super) async fn remove(
    State(state): State<AppState>,
    _person: SignedIn,
    Path((project_id, id)): Path<(String, String)>,
) -> ApiResult {
    let project = projects::known(&state, &project_id).await?;
    match state.deps.work.remove_command(&project.id, &id).await {
        Ok(Removal::Removed) => Ok(json_response(
            StatusCode::OK,
            &status_body(&[("status", "deleted")]),
        )),
        Ok(Removal::Missing | Removal::InUse) => Err(ApiError::not_found(NOT_FOUND)),
        Err(err) => Err(ApiError::internal("failed to remove the command", &err)),
    }
}

pub(super) async fn run(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path((unit_id, id)): Path<(String, String)>,
) -> ApiResult {
    let (api, unit, session) = ready_session(&state, &caller, &unit_id).await?;
    let command = state
        .deps
        .work
        .get_command(&unit.project_id, &id)
        .await
        .map_err(|err| ApiError::internal("failed to get the command", &err))?
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))?
        .command;
    let kind = command.kind();
    if !offered(&api, &session)
        .await?
        .iter()
        .any(|o| o.kind == kind)
    {
        return Err(ApiError::conflict(format!(
            "this worker does not offer {kind}"
        )));
    }
    match api.run_command(&session, &command).await {
        Ok(info) => Ok(json_response(StatusCode::CREATED, &info)),
        Err(AttachError::NotAvailable) => Err(ApiError::conflict(NOT_READY)),
        Err(AttachError::NoConnection) => Err(ApiError::conflict(
            StartError::NoConnection(kind.agent().unwrap_or(session.agent)).to_string(),
        )),
        Err(err) => Err(ApiError::internal("failed to run the command", &err)),
    }
}
