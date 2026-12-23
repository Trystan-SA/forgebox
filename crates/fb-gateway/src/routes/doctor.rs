use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use fb_storage::{CLAUDE_PROVIDER, Diagnosis, Examiner, Harness, diagnosable};
use serde::{Deserialize, Serialize};

use super::units::visible_unit;
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::state::{AppState, Caller, SignedIn};

const ALREADY_RUNNING: &str = "a diagnosis is already running";

#[derive(Serialize)]
struct Choice {
    id: String,
    label: String,
    models: Vec<ModelChoice>,
}

#[derive(Serialize)]
struct ModelChoice {
    id: String,
    label: String,
}

async fn claude_choice(state: &AppState, user_id: &str) -> Result<Option<Choice>, ApiError> {
    let Some(workbench) = &state.deps.workbench else {
        return Ok(None);
    };
    let connected = workbench
        .claude_signed_in(user_id)
        .await
        .map_err(|err| ApiError::internal("failed to read the Claude connection", &err))?;
    if !connected {
        return Ok(None);
    }
    let default = ModelChoice {
        id: String::new(),
        label: "Default".to_owned(),
    };
    let offered = Harness::ClaudeCode
        .info()
        .models
        .iter()
        .map(|model| ModelChoice {
            id: model.id.to_owned(),
            label: model.label.to_owned(),
        });
    Ok(Some(Choice {
        id: CLAUDE_PROVIDER.to_owned(),
        label: "Claude".to_owned(),
        models: std::iter::once(default).chain(offered).collect(),
    }))
}

async fn choices(state: &AppState, user_id: &str) -> Result<Vec<Choice>, ApiError> {
    let mut configured: Vec<Choice> = state
        .deps
        .registry
        .list_providers()
        .into_iter()
        .map(|provider| Choice {
            id: provider.name.clone(),
            label: provider.name,
            models: provider
                .models
                .into_iter()
                .map(|model| ModelChoice {
                    id: model.id,
                    label: model.name,
                })
                .collect(),
        })
        .collect();
    configured.sort_by(|a, b| a.label.cmp(&b.label));
    Ok(claude_choice(state, user_id)
        .await?
        .into_iter()
        .chain(configured)
        .collect())
}

pub(super) async fn providers(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
) -> ApiResult {
    let choices = choices(&state, &caller.user_id).await?;
    Ok(json_response(StatusCode::OK, &choices))
}

pub(super) async fn list(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> ApiResult {
    visible_unit(&state, &caller, &id).await?;
    match state.deps.work.list_diagnoses(&id).await {
        Ok(diagnoses) => Ok(json_response(StatusCode::OK, &diagnoses)),
        Err(err) => Err(ApiError::internal("failed to list diagnoses", &err)),
    }
}

#[derive(Debug, Default, Deserialize)]
struct Ask {
    #[serde(default, deserialize_with = "nullable")]
    provider: String,
    #[serde(default, deserialize_with = "nullable")]
    model: String,
}

pub(super) async fn create(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult {
    visible_unit(&state, &caller, &id).await?;
    let ask: Ask = decode_body(&body)?;
    if Examiner::parse(&ask.provider).is_none() {
        return Err(ApiError::bad_request("provider is required"));
    }
    let provider = ask.provider.trim();
    let choice = choices(&state, &caller.user_id)
        .await?
        .into_iter()
        .find(|choice| choice.id == provider)
        .ok_or_else(|| ApiError::bad_request(format!("provider {provider:?} is not available")))?;
    if !choice.models.iter().any(|model| model.id == ask.model) {
        return Err(ApiError::bad_request(if ask.model.is_empty() {
            "model is required".to_owned()
        } else {
            format!("model {:?} is not offered by {provider}", ask.model)
        }));
    }
    let runs = state
        .deps
        .work
        .list_runs(&id)
        .await
        .map_err(|err| ApiError::internal("failed to list runs", &err))?;
    diagnosable(&runs).map_err(|err| ApiError::conflict(err.to_string()))?;
    let asked = Diagnosis::asked(&id, provider, &ask.model, &caller.user_id);
    let opened = state
        .deps
        .work
        .open_diagnosis(&asked)
        .await
        .map_err(|err| ApiError::internal("failed to ask for a diagnosis", &err))?;
    if !opened {
        return Err(ApiError::conflict(ALREADY_RUNNING));
    }
    Ok(json_response(StatusCode::ACCEPTED, &asked))
}
