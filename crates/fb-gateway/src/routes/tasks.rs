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

/// `POST /api/v1/tasks`: records the task as pending and hands it to the
/// in-process worker, if there is one (specs 14.3.3: the gateway never runs a
/// task itself). The answer is the Go one, `202 {"status":"running",
/// "task_id":...}`, so the dashboard starts polling at once.
pub(super) async fn create(
    State(state): State<AppState>,
    caller: Caller,
    body: Bytes,
) -> ApiResult {
    let req: CreateTask = decode_body(&body)?;
    if req.prompt.is_empty() {
        return Err(ApiError::bad_request("prompt is required"));
    }
    // An unparsable timeout means "default", as in Go (error ignored).
    let timeout = fb_config::duration::parse(&req.timeout)
        .ok()
        .filter(|d| !d.is_zero());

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
    // Persist before anything runs so GET /tasks/{id} answers the
    // dashboard's poll at once.
    if let Err(err) = state.deps.store.create_task(&record).await {
        tracing::error!(task_id = %task_id, error = %err, "create task record");
        return Err(ApiError::internal("failed to create task"));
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

/// `GET /api/v1/tasks/{id}`.
pub(super) async fn get_one(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    match state.deps.store.get_task(&id).await {
        Ok(task) => Ok(json_response(StatusCode::OK, &task)),
        Err(err) => Err(ApiError::from_lookup(
            &err,
            "get task",
            "task not found",
            "failed to get task",
        )),
    }
}

/// `DELETE /api/v1/tasks/{id}`. A stub in Go (it never canceled anything)
/// and still one: the engine has no cancellation entry point yet.
pub(super) async fn cancel(Path(id): Path<String>) -> ApiResult {
    Ok(json_response(
        StatusCode::OK,
        &status_body(&[("task_id", &id), ("status", "canceled")]),
    ))
}

/// `GET /api/v1/tasks`: the caller's 50 latest.
pub(super) async fn list(State(state): State<AppState>, caller: Caller) -> ApiResult {
    let filter = TaskFilter {
        user_id: Some(caller.user_id),
        limit: 50,
        ..TaskFilter::default()
    };
    match state.deps.store.list_tasks(&filter).await {
        Ok(tasks) => Ok(json_response(StatusCode::OK, &tasks)),
        Err(err) => {
            tracing::error!(error = %err, "list tasks");
            Err(ApiError::internal("failed to list tasks"))
        }
    }
}
