use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::IntoResponse;
use chrono::Utc;
use fb_sdk::{AutomationFilter, AutomationRecord};
use serde::Deserialize;

use super::status_body;
use crate::automation_yaml::automation_to_yaml;
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::state::{AppState, Caller};

/// `GET /api/v1/automations`.
pub(super) async fn list(State(state): State<AppState>, caller: Caller) -> ApiResult {
    let filter = AutomationFilter {
        user_id: Some(caller.user_id),
        limit: 100,
        ..AutomationFilter::default()
    };
    match state.deps.store.list_automations(&filter).await {
        Ok(items) => Ok(json_response(StatusCode::OK, &items)),
        Err(err) => {
            tracing::error!(error = %err, "failed to list automations");
            Err(ApiError::internal("failed to list automations"))
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct CreateAutomation {
    #[serde(default, deserialize_with = "nullable")]
    name: String,
    #[serde(default, deserialize_with = "nullable")]
    description: String,
    #[serde(default, deserialize_with = "nullable")]
    sharing: String,
    #[serde(default, deserialize_with = "nullable")]
    team_id: String,
    #[serde(default, deserialize_with = "nullable")]
    trigger: String,
    #[serde(default, deserialize_with = "nullable")]
    nodes: String,
    #[serde(default, deserialize_with = "nullable")]
    edges: String,
}

fn or_default(value: String, default: &str) -> String {
    if value.is_empty() {
        default.to_owned()
    } else {
        value
    }
}

/// `POST /api/v1/automations`.
pub(super) async fn create(
    State(state): State<AppState>,
    caller: Caller,
    body: Bytes,
) -> ApiResult {
    let req: CreateAutomation = decode_body(&body)?;
    if req.name.is_empty() {
        return Err(ApiError::bad_request("name is required"));
    }
    let now = Utc::now();
    let automation = AutomationRecord {
        id: uuid::Uuid::new_v4().to_string(),
        name: req.name,
        description: req.description,
        created_by: caller.user_id,
        sharing: or_default(req.sharing, "personal"),
        team_id: req.team_id,
        trigger: or_default(req.trigger, "{}"),
        nodes: or_default(req.nodes, "[]"),
        edges: or_default(req.edges, "[]"),
        enabled: true,
        created_at: now,
        updated_at: now,
    };
    if let Err(err) = state.deps.store.create_automation(&automation).await {
        tracing::error!(error = %err, "failed to create automation");
        return Err(ApiError::internal("failed to create automation"));
    }
    Ok(json_response(StatusCode::CREATED, &automation))
}

async fn fetch(state: &AppState, id: &str) -> Result<AutomationRecord, ApiError> {
    state.deps.store.get_automation(id).await.map_err(|err| {
        ApiError::from_lookup(
            &err,
            "get automation",
            "automation not found",
            "failed to get automation",
        )
    })
}

/// `GET /api/v1/automations/{id}`.
pub(super) async fn get_one(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    Ok(json_response(StatusCode::OK, &fetch(&state, &id).await?))
}

/// `GET /api/v1/automations/{id}/yaml`.
pub(super) async fn yaml(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let automation = fetch(&state, &id).await?;
    match automation_to_yaml(&automation) {
        Ok(text) => Ok((
            StatusCode::OK,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/yaml; charset=utf-8"),
            )],
            text,
        )
            .into_response()),
        Err(err) => {
            tracing::error!(error = %err, automation_id = %id, "failed to serialize automation as yaml");
            Err(ApiError::internal("failed to serialize automation"))
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct UpdateAutomation {
    name: Option<String>,
    description: Option<String>,
    sharing: Option<String>,
    team_id: Option<String>,
    trigger: Option<String>,
    nodes: Option<String>,
    edges: Option<String>,
    enabled: Option<bool>,
}

/// `PUT /api/v1/automations/{id}`: partial update.
pub(super) async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let mut automation = fetch(&state, &id).await?;
    let req: UpdateAutomation = decode_body(&body)?;

    if let Some(v) = req.name {
        automation.name = v;
    }
    if let Some(v) = req.description {
        automation.description = v;
    }
    if let Some(v) = req.sharing {
        automation.sharing = v;
    }
    if let Some(v) = req.team_id {
        automation.team_id = v;
    }
    if let Some(v) = req.trigger {
        automation.trigger = v;
    }
    if let Some(v) = req.nodes {
        automation.nodes = v;
    }
    if let Some(v) = req.edges {
        automation.edges = v;
    }
    if let Some(v) = req.enabled {
        automation.enabled = v;
    }
    automation.updated_at = Utc::now();

    if let Err(err) = state.deps.store.update_automation(&automation).await {
        tracing::error!(error = %err, "failed to update automation");
        return Err(ApiError::internal("failed to update automation"));
    }
    Ok(json_response(StatusCode::OK, &automation))
}

/// `DELETE /api/v1/automations/{id}`.
pub(super) async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    if let Err(err) = state.deps.store.delete_automation(&id).await {
        tracing::error!(error = %err, "failed to delete automation");
        return Err(ApiError::internal("failed to delete automation"));
    }
    Ok(json_response(
        StatusCode::OK,
        &status_body(&[("status", "deleted")]),
    ))
}
