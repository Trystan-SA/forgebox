use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::Utc;
use fb_sdk::{AppFilter, AppRecord, AppStatus};
use serde::Deserialize;

use super::status_body;
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::state::{AppState, Caller};

/// `GET /api/v1/apps`.
pub(super) async fn list(State(state): State<AppState>, caller: Caller) -> ApiResult {
    let filter = AppFilter {
        user_id: Some(caller.user_id),
        limit: 100,
        ..AppFilter::default()
    };
    match state.deps.store.list_apps(&filter).await {
        Ok(apps) => Ok(json_response(StatusCode::OK, &apps)),
        Err(err) => {
            tracing::error!(error = %err, "failed to list apps");
            Err(ApiError::internal("failed to list apps"))
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct CreateApp {
    #[serde(default, deserialize_with = "nullable")]
    name: String,
    #[serde(default, deserialize_with = "nullable")]
    description: String,
    #[serde(default, deserialize_with = "nullable")]
    sharing: String,
    #[serde(default, deserialize_with = "nullable")]
    team_id: String,
    #[serde(default, deserialize_with = "nullable")]
    tools: String,
    #[serde(default, deserialize_with = "nullable")]
    config: String,
}

/// `POST /api/v1/apps`.
pub(super) async fn create(
    State(state): State<AppState>,
    caller: Caller,
    body: Bytes,
) -> ApiResult {
    let req: CreateApp = decode_body(&body)?;
    if req.name.is_empty() {
        return Err(ApiError::bad_request("name is required"));
    }
    let now = Utc::now();
    let app = AppRecord {
        id: uuid::Uuid::new_v4().to_string(),
        name: req.name,
        description: req.description,
        created_by: caller.user_id,
        sharing: or_default(req.sharing, "personal"),
        team_id: req.team_id,
        status: AppStatus::Draft,
        tools: or_default(req.tools, "[]"),
        config: or_default(req.config, "{}"),
        enabled: true,
        created_at: now,
        updated_at: now,
        ..AppRecord::default()
    };
    if let Err(err) = state.deps.store.create_app(&app).await {
        tracing::error!(error = %err, "failed to create app");
        return Err(ApiError::internal("failed to create app"));
    }
    Ok(json_response(StatusCode::CREATED, &app))
}

fn or_default(value: String, default: &str) -> String {
    if value.is_empty() {
        default.to_owned()
    } else {
        value
    }
}

/// `GET /api/v1/apps/{id}`.
pub(super) async fn get_one(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    match state.deps.store.get_app(&id).await {
        Ok(app) => Ok(json_response(StatusCode::OK, &app)),
        Err(err) => Err(ApiError::from_lookup(
            &err,
            "get app",
            "app not found",
            "failed to get app",
        )),
    }
}

#[derive(Debug, Default, Deserialize)]
struct UpdateApp {
    name: Option<String>,
    description: Option<String>,
    sharing: Option<String>,
    team_id: Option<String>,
    status: Option<AppStatus>,
    tools: Option<String>,
    config: Option<String>,
    url: Option<String>,
    enabled: Option<bool>,
}

/// `PUT /api/v1/apps/{id}`: partial update.
pub(super) async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let mut app = state.deps.store.get_app(&id).await.map_err(|err| {
        ApiError::from_lookup(&err, "get app", "app not found", "failed to get app")
    })?;
    let req: UpdateApp = decode_body(&body)?;

    if let Some(v) = req.name {
        app.name = v;
    }
    if let Some(v) = req.description {
        app.description = v;
    }
    if let Some(v) = req.sharing {
        app.sharing = v;
    }
    if let Some(v) = req.team_id {
        app.team_id = v;
    }
    if let Some(v) = req.status {
        app.status = v;
    }
    if let Some(v) = req.tools {
        app.tools = v;
    }
    if let Some(v) = req.config {
        app.config = v;
    }
    if let Some(v) = req.url {
        app.url = v;
    }
    if let Some(v) = req.enabled {
        app.enabled = v;
    }
    app.updated_at = Utc::now();

    if let Err(err) = state.deps.store.update_app(&app).await {
        tracing::error!(error = %err, "failed to update app");
        return Err(ApiError::internal("failed to update app"));
    }
    Ok(json_response(StatusCode::OK, &app))
}

/// `DELETE /api/v1/apps/{id}`.
pub(super) async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    if let Err(err) = state.deps.store.delete_app(&id).await {
        tracing::error!(error = %err, "failed to delete app");
        return Err(ApiError::internal("failed to delete app"));
    }
    Ok(json_response(
        StatusCode::OK,
        &status_body(&[("status", "deleted")]),
    ))
}
