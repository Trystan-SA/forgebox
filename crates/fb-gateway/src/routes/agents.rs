//! Agent CRUD (specs 1.0.0). Validation follows 1.2.3: sharing values,
//! provider and model existence, tool-name allow-list.

use std::collections::HashSet;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::Utc;
use fb_sdk::{AgentFilter, AgentRecord};
use serde::Deserialize;

use super::status_body;
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::state::{AppState, Caller};

fn valid_sharing(value: &str) -> bool {
    matches!(value, "personal" | "team" | "org")
}

/// Checks that the provider, model and tool names of an incoming agent
/// correspond to what the gateway knows. Provider and model are optional;
/// tools must be a JSON array of registered tool names when non-empty.
fn validate_refs(
    state: &AppState,
    provider: &str,
    model: &str,
    tools_json: &str,
) -> Result<(), String> {
    let registry = &state.deps.registry;
    if !provider.is_empty() {
        let plugin = registry
            .get_provider(provider)
            .map_err(|_| format!("provider {provider:?} is not configured"))?;
        if !model.is_empty() && !plugin.models().iter().any(|m| m.id == model) {
            return Err(format!(
                "model {model:?} is not available on provider {provider:?}"
            ));
        }
    }
    if !tools_json.is_empty() && tools_json != "[]" {
        let names = serde_json::from_str::<Option<Vec<String>>>(tools_json)
            .map_err(|_| "tools must be a JSON array of strings".to_owned())?
            .unwrap_or_default();
        let known: HashSet<String> = registry
            .list_tools()
            .iter()
            .map(|t| t.name().to_owned())
            .collect();
        if let Some(unknown) = names.iter().find(|n| !known.contains(*n)) {
            return Err(format!("tool {unknown:?} is not registered"));
        }
    }
    Ok(())
}

/// `GET /api/v1/agents`.
pub(super) async fn list(State(state): State<AppState>, caller: Caller) -> ApiResult {
    let filter = AgentFilter {
        user_id: Some(caller.user_id),
        limit: 100,
        ..AgentFilter::default()
    };
    match state.deps.store.list_agents(&filter).await {
        Ok(agents) => Ok(json_response(StatusCode::OK, &agents)),
        Err(err) => {
            tracing::error!(error = %err, "failed to list agents");
            Err(ApiError::internal("failed to list agents"))
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct CreateAgent {
    #[serde(default, deserialize_with = "nullable")]
    name: String,
    #[serde(default, deserialize_with = "nullable")]
    description: String,
    #[serde(default, deserialize_with = "nullable")]
    system_prompt: String,
    #[serde(default, deserialize_with = "nullable")]
    provider: String,
    #[serde(default, deserialize_with = "nullable")]
    model: String,
    #[serde(default, deserialize_with = "nullable")]
    tools: String,
    #[serde(default, deserialize_with = "nullable")]
    sharing: String,
    #[serde(default, deserialize_with = "nullable")]
    team_id: String,
}

/// `POST /api/v1/agents`.
pub(super) async fn create(
    State(state): State<AppState>,
    caller: Caller,
    body: Bytes,
) -> ApiResult {
    let mut req: CreateAgent = decode_body(&body)?;
    if req.name.trim().is_empty() {
        return Err(ApiError::bad_request("name is required"));
    }
    if req.sharing.is_empty() {
        req.sharing = "personal".to_owned();
    }
    if !valid_sharing(&req.sharing) {
        return Err(ApiError::bad_request(format!(
            "invalid sharing {:?}",
            req.sharing
        )));
    }
    if req.sharing == "team" && req.team_id.is_empty() {
        return Err(ApiError::bad_request(
            "team_id is required when sharing is team",
        ));
    }
    if req.tools.is_empty() {
        req.tools = "[]".to_owned();
    }
    validate_refs(&state, &req.provider, &req.model, &req.tools).map_err(ApiError::bad_request)?;

    let now = Utc::now();
    let agent = AgentRecord {
        id: uuid::Uuid::new_v4().to_string(),
        name: req.name.trim().to_owned(),
        description: req.description,
        system_prompt: req.system_prompt,
        provider: req.provider,
        model: req.model,
        tools: req.tools,
        sharing: req.sharing,
        team_id: req.team_id,
        created_by: caller.user_id,
        created_at: now,
        updated_at: now,
    };
    if let Err(err) = state.deps.store.create_agent(&agent).await {
        tracing::error!(error = %err, "failed to create agent");
        return Err(ApiError::internal("failed to create agent"));
    }
    Ok(json_response(StatusCode::CREATED, &agent))
}

async fn fetch(state: &AppState, id: &str) -> Result<AgentRecord, ApiError> {
    state.deps.store.get_agent(id).await.map_err(|err| {
        ApiError::from_lookup(&err, "get agent", "agent not found", "failed to get agent")
    })
}

/// `GET /api/v1/agents/{id}`.
pub(super) async fn get_one(
    State(state): State<AppState>,
    _caller: Caller,
    Path(id): Path<String>,
) -> ApiResult {
    Ok(json_response(StatusCode::OK, &fetch(&state, &id).await?))
}

#[derive(Debug, Default, Deserialize)]
struct UpdateAgent {
    name: Option<String>,
    description: Option<String>,
    system_prompt: Option<String>,
    provider: Option<String>,
    model: Option<String>,
    tools: Option<String>,
    sharing: Option<String>,
    team_id: Option<String>,
}

/// `PUT /api/v1/agents/{id}`: partial update, re-validated as a whole.
pub(super) async fn update(
    State(state): State<AppState>,
    _caller: Caller,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let mut agent = fetch(&state, &id).await?;
    let req: UpdateAgent = decode_body(&body)?;

    if let Some(name) = req.name {
        if name.trim().is_empty() {
            return Err(ApiError::bad_request("name cannot be empty"));
        }
        agent.name = name.trim().to_owned();
    }
    if let Some(v) = req.description {
        agent.description = v;
    }
    if let Some(v) = req.system_prompt {
        agent.system_prompt = v;
    }
    if let Some(v) = req.provider {
        agent.provider = v;
    }
    if let Some(v) = req.model {
        agent.model = v;
    }
    if let Some(v) = req.tools {
        agent.tools = v;
    }
    if let Some(sharing) = req.sharing {
        if !valid_sharing(&sharing) {
            return Err(ApiError::bad_request(format!(
                "invalid sharing {sharing:?}"
            )));
        }
        agent.sharing = sharing;
    }
    if let Some(v) = req.team_id {
        agent.team_id = v;
    }
    if agent.sharing == "team" && agent.team_id.is_empty() {
        return Err(ApiError::bad_request(
            "team_id is required when sharing is team",
        ));
    }
    validate_refs(&state, &agent.provider, &agent.model, &agent.tools)
        .map_err(ApiError::bad_request)?;

    if let Err(err) = state.deps.store.update_agent(&agent).await {
        tracing::error!(error = %err, "failed to update agent");
        return Err(ApiError::internal("failed to update agent"));
    }
    Ok(json_response(StatusCode::OK, &agent))
}

/// `DELETE /api/v1/agents/{id}`.
pub(super) async fn remove(
    State(state): State<AppState>,
    _caller: Caller,
    Path(id): Path<String>,
) -> ApiResult {
    if let Err(err) = state.deps.store.delete_agent(&id).await {
        tracing::error!(error = %err, "failed to delete agent");
        return Err(ApiError::internal("failed to delete agent"));
    }
    Ok(json_response(
        StatusCode::OK,
        &status_body(&[("status", "deleted")]),
    ))
}
