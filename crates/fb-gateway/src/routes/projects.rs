use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::Utc;
use fb_storage::{Addition, Project, Removal, Repository};
use serde::Deserialize;

use super::status_body;
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::state::{AppState, Manager};

pub(super) const NOT_FOUND: &str = "project not found";

fn failed(err: &fb_storage::Error, message: &'static str) -> ApiError {
    tracing::error!(error = %err, "{message}");
    ApiError::internal(message)
}

pub(super) async fn known(state: &AppState, id: &str) -> Result<Project, ApiError> {
    if id.trim().is_empty() {
        return Err(ApiError::bad_request("project_id is required"));
    }
    state
        .deps
        .work
        .get_project(id)
        .await
        .map_err(|err| failed(&err, "failed to get project"))?
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))
}

pub(super) async fn list(State(state): State<AppState>) -> ApiResult {
    match state.deps.work.list_projects().await {
        Ok(projects) => Ok(json_response(StatusCode::OK, &projects)),
        Err(err) => Err(failed(&err, "failed to list projects")),
    }
}

#[derive(Debug, Default, Deserialize)]
struct Create {
    #[serde(default, deserialize_with = "nullable")]
    repository: String,
    #[serde(default, deserialize_with = "nullable")]
    name: String,
}

pub(super) async fn create(
    State(state): State<AppState>,
    Manager(caller): Manager,
    body: Bytes,
) -> ApiResult {
    let req: Create = decode_body(&body)?;
    let repository =
        Repository::parse(&req.repository).map_err(|err| ApiError::bad_request(err.to_string()))?;
    let name = match req.name.trim() {
        "" => repository.name(),
        given => given,
    };
    let now = Utc::now();
    let project = Project {
        id: uuid::Uuid::new_v4().to_string(),
        name: name.to_owned(),
        repository: repository.address().to_owned(),
        created_by: caller.user_id,
        created_at: now,
        updated_at: now,
    };
    match state.deps.work.create_project(&project).await {
        Ok(Addition::Added) => Ok(json_response(StatusCode::CREATED, &project)),
        Ok(Addition::Duplicate) => Err(ApiError::conflict("project already added")),
        Err(err) => Err(failed(&err, "failed to add project")),
    }
}

pub(super) async fn remove(
    State(state): State<AppState>,
    _manager: Manager,
    Path(id): Path<String>,
) -> ApiResult {
    match state.deps.work.delete_project(&id).await {
        Ok(Removal::Removed) => Ok(json_response(
            StatusCode::OK,
            &status_body(&[("status", "deleted")]),
        )),
        Ok(Removal::Missing) => Err(ApiError::not_found(NOT_FOUND)),
        Ok(Removal::InUse) => Err(ApiError::conflict(
            "project holds units of work or factories",
        )),
        Err(err) => Err(failed(&err, "failed to delete project")),
    }
}
