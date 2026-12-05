use std::collections::HashSet;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::Utc;
use fb_storage::{Factory, Line, Removal};
use serde::Deserialize;

use super::{projects, status_body};
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::state::{AppState, Caller};

const NOT_FOUND: &str = "factory not found";

fn failed(err: &fb_storage::Error, message: &'static str) -> ApiError {
    tracing::error!(error = %err, "{message}");
    ApiError::internal(message)
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct ListQuery {
    #[serde(default)]
    project_id: String,
}

pub(super) async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> ApiResult {
    let project_id = Some(query.project_id.as_str()).filter(|id| !id.is_empty());
    match state.deps.work.list_factories(project_id).await {
        Ok(factories) => Ok(json_response(StatusCode::OK, &factories)),
        Err(err) => Err(failed(&err, "failed to list factories")),
    }
}

#[derive(Debug, Default, Deserialize)]
struct Create {
    #[serde(default, deserialize_with = "nullable")]
    project_id: String,
    #[serde(default, deserialize_with = "nullable")]
    name: String,
    #[serde(default, deserialize_with = "nullable")]
    lines: Vec<String>,
}

async fn lines(state: &AppState, automation_ids: &[String]) -> Result<Vec<Line>, ApiError> {
    let mut seen = HashSet::new();
    let mut lines = Vec::with_capacity(automation_ids.len());
    for id in automation_ids {
        if !seen.insert(id.as_str()) {
            return Err(ApiError::bad_request(format!(
                "automation listed twice: {id}"
            )));
        }
        match state.deps.store.get_automation(id).await {
            Ok(automation) => lines.push(Line {
                automation_id: automation.id,
                name: automation.name,
            }),
            Err(fb_sdk::Error::NotFound(_)) => {
                return Err(ApiError::bad_request(format!("unknown automation: {id}")));
            }
            Err(err) => {
                tracing::error!(error = %err, "failed to get automation");
                return Err(ApiError::internal("failed to get automation"));
            }
        }
    }
    Ok(lines)
}

pub(super) async fn create(
    State(state): State<AppState>,
    caller: Caller,
    body: Bytes,
) -> ApiResult {
    let req: Create = decode_body(&body)?;
    if req.name.trim().is_empty() {
        return Err(ApiError::bad_request("name is required"));
    }
    let project = projects::known(&state, &req.project_id).await?;
    let now = Utc::now();
    let factory = Factory {
        id: uuid::Uuid::new_v4().to_string(),
        project_id: project.id,
        name: req.name,
        lines: lines(&state, &req.lines).await?,
        created_by: caller.user_id,
        created_at: now,
        updated_at: now,
    };
    if let Err(err) = state.deps.work.create_factory(&factory).await {
        return Err(failed(&err, "failed to create factory"));
    }
    Ok(json_response(StatusCode::CREATED, &factory))
}

pub(super) async fn get_one(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    match state.deps.work.get_factory(&id).await {
        Ok(Some(factory)) => Ok(json_response(StatusCode::OK, &factory)),
        Ok(None) => Err(ApiError::not_found(NOT_FOUND)),
        Err(err) => Err(failed(&err, "failed to get factory")),
    }
}

pub(super) async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    match state.deps.work.delete_factory(&id).await {
        Ok(Removal::Removed) => Ok(json_response(
            StatusCode::OK,
            &status_body(&[("status", "deleted")]),
        )),
        Ok(Removal::Missing) => Err(ApiError::not_found(NOT_FOUND)),
        Ok(Removal::InUse) => Err(ApiError::conflict("factory holds units of work")),
        Err(err) => Err(failed(&err, "failed to delete factory")),
    }
}
