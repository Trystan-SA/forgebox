use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::Utc;
use fb_sdk::{TaskFilter, TaskRecord, TaskStatus};
use serde::Deserialize;

use super::status_body;
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::ports::{DispatchRequest, RunOptions};
use crate::state::{AppState, Caller};

#[derive(Debug, Default, Deserialize)]
struct CreateTask {
    #[serde(default, deserialize_with = "nullable")]
    prompt: String,
    #[serde(default, deserialize_with = "nullable")]
    provider: String,
    #[serde(default, deserialize_with = "nullable")]
    model: String,
    #[serde(default, deserialize_with = "nullable")]
    timeout: String,
    #[serde(default, deserialize_with = "nullable")]
    memory_mb: i64,
    #[serde(default, deserialize_with = "nullable")]
    vcpus: i64,
    #[serde(default, deserialize_with = "nullable")]
    network_access: bool,
}

fn timeout_of(raw: &str) -> Result<Option<std::time::Duration>, ApiError> {
    if raw.is_empty() {
        return Ok(None);
    }
    let timeout = fb_config::duration::parse(raw).map_err(|err| {
        ApiError::bad_request(format!(
            "timeout must be a duration such as \"90s\" or \"5m\": {err}"
        ))
    })?;
    Ok(Some(timeout).filter(|d| !d.is_zero()))
}

pub(super) async fn create(
    State(state): State<AppState>,
    caller: Caller,
    body: Bytes,
) -> ApiResult {
    let req: CreateTask = decode_body(&body)?;
    if req.prompt.is_empty() {
        return Err(ApiError::bad_request("prompt is required"));
    }
    let timeout = timeout_of(&req.timeout)?;

    let task_id = uuid::Uuid::new_v4().to_string();
    let record = TaskRecord {
        id: task_id.clone(),
        status: TaskStatus::Pending,
        prompt: req.prompt,
        provider: req.provider,
        model: req.model,
        user_id: caller.user_id.clone(),
        created_at: Utc::now(),
        ..TaskRecord::default()
    };
    if let Err(err) = state.deps.store.create_task(&record).await {
        return Err(ApiError::internal("failed to create task", &err));
    }

    if let Some(dispatcher) = &state.deps.dispatcher {
        dispatcher
            .dispatch(DispatchRequest {
                task_id: task_id.clone(),
                user_id: caller.user_id,
                audience: caller.audience,
                options: RunOptions {
                    memory_mb: req.memory_mb,
                    vcpus: req.vcpus,
                    timeout,
                    network_access: req.network_access,
                },
            })
            .await;
    }

    Ok(json_response(
        StatusCode::ACCEPTED,
        &status_body(&[("task_id", &task_id), ("status", "running")]),
    ))
}

pub(super) async fn get_one(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    match state.deps.store.get_task(&id).await {
        Ok(task) => Ok(json_response(StatusCode::OK, &task)),
        Err(err) => Err(ApiError::from_lookup(
            &err,
            "task not found",
            "failed to get task",
        )),
    }
}

pub(super) async fn cancel(Path(id): Path<String>) -> ApiResult {
    Ok(json_response(
        StatusCode::OK,
        &status_body(&[("task_id", &id), ("status", "canceled")]),
    ))
}

pub(super) async fn list(State(state): State<AppState>, caller: Caller) -> ApiResult {
    let filter = TaskFilter {
        user_id: Some(caller.user_id),
        limit: 50,
        ..TaskFilter::default()
    };
    match state.deps.store.list_tasks(&filter).await {
        Ok(tasks) => Ok(json_response(StatusCode::OK, &tasks)),
        Err(err) => Err(ApiError::internal("failed to list tasks", &err)),
    }
}
