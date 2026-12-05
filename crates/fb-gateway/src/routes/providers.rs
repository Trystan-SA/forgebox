use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::Utc;
use fb_sdk::{PluginMeta, PluginType, ProviderRecord, ToolSchema};
use serde::Deserialize;
use serde_json::{Map, Value};

use super::status_body;
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::state::AppState;

/// `GET /api/v1/providers`.
pub(super) async fn list(State(state): State<AppState>) -> ApiResult {
    Ok(json_response(
        StatusCode::OK,
        &state.deps.registry.list_providers(),
    ))
}

/// `GET /api/v1/tools`.
pub(super) async fn list_tools(State(state): State<AppState>) -> ApiResult {
    let schemas: Vec<ToolSchema> = state
        .deps
        .registry
        .list_tools()
        .iter()
        .map(|tool| tool.schema())
        .collect();
    Ok(json_response(StatusCode::OK, &schemas))
}

#[derive(Debug, Default, Deserialize)]
struct CreateProvider {
    #[serde(default, rename = "type", deserialize_with = "nullable")]
    provider_type: String,
    #[serde(default, deserialize_with = "nullable")]
    config: Map<String, Value>,
}

/// `POST /api/v1/providers`: validates the config by initialising a
/// throwaway plugin, stores it sealed, and registers it live (specs 3.1.2).
pub(super) async fn create(State(state): State<AppState>, body: Bytes) -> ApiResult {
    let deps = &state.deps;
    let Some(secret_box) = &deps.secret_box else {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "encryption key not configured",
        ));
    };
    let req: CreateProvider = decode_body(&body)?;
    let provider_type = req.provider_type.trim().to_owned();
    if provider_type.is_empty() {
        return Err(ApiError::bad_request("type is required"));
    }

    // The display name is derived from the type; reject unknown types before
    // touching the registry or the database.
    let Some(label) = fb_plugins::label_for_type(&provider_type) else {
        return Err(ApiError::bad_request(format!(
            "unknown provider type {provider_type:?}"
        )));
    };

    // One stored provider per type.
    let rows = deps.store.list_providers().await.map_err(|err| {
        tracing::error!(error = %err, "list providers for dedup");
        ApiError::internal("load providers")
    })?;
    if rows.iter().any(|row| row.provider_type == provider_type) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("provider type {provider_type:?} is already configured"),
        ));
    }
    // Also a conflict with a registry key (a built-in under the same label).
    if deps.registry.get_provider(label).is_ok() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("provider {label:?} already in use"),
        ));
    }

    // Catch bad config (wrong key prefix, missing fields) before persisting.
    let probe = fb_plugins::new_provider(&provider_type)
        .map_err(|err| ApiError::bad_request(err.to_string()))?;
    probe
        .init(req.config.clone())
        .await
        .map_err(|err| ApiError::bad_request(format!("invalid provider config: {err}")))?;
    if let Err(err) = probe.shutdown().await {
        tracing::debug!(error = %err, "probe shutdown");
    }

    let config_json = serde_json::to_vec(&req.config).map_err(|err| {
        tracing::error!(error = %err, "marshal provider config");
        ApiError::internal("marshal config")
    })?;
    let sealed = secret_box.encrypt(&config_json).map_err(|err| {
        tracing::error!(error = %err, "encrypt provider config");
        ApiError::internal("encrypt config")
    })?;

    let now = Utc::now();
    let record = ProviderRecord {
        id: uuid::Uuid::new_v4().to_string(),
        provider_type: provider_type.clone(),
        name: label.to_owned(),
        config_encrypted: sealed,
        created_at: now,
        updated_at: now,
    };
    if let Err(err) = deps.store.create_provider(&record).await {
        tracing::error!(error = %err, "create provider row");
        return Err(ApiError::internal("save provider"));
    }
    if let Err(err) = deps.registry.add_stored_provider(&record, secret_box).await {
        // Roll back the row so the next attempt works.
        if let Err(rollback) = deps.store.delete_provider(&record.id).await {
            tracing::error!(error = %rollback, "roll back provider row");
        }
        tracing::error!(error = %err, "register provider");
        return Err(ApiError::internal(format!("register provider: {err}")));
    }
    Ok(json_response(
        StatusCode::CREATED,
        &PluginMeta {
            id: record.id,
            name: record.name,
            plugin_type: PluginType::Provider,
            provider_type: record.provider_type,
            ..PluginMeta::default()
        },
    ))
}

/// `DELETE /api/v1/providers/{id}`.
pub(super) async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let deps = &state.deps;
    let record = deps.store.get_provider(&id).await.map_err(|err| {
        ApiError::from_lookup(
            &err,
            "get provider",
            "provider not found",
            "delete provider",
        )
    })?;
    if let Err(err) = deps.store.delete_provider(&id).await {
        tracing::error!(error = %err, "delete provider row");
        return Err(ApiError::internal("delete provider"));
    }
    deps.registry.unregister_provider_by_id(&id).await;
    Ok(json_response(
        StatusCode::OK,
        &status_body(&[("id", &record.id), ("status", "deleted")]),
    ))
}
