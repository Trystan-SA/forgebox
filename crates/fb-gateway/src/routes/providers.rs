use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::Utc;
use fb_sdk::{PluginMeta, PluginType, ProviderRecord, ToolSchema};
use serde::Deserialize;
use serde_json::{Map, Value};

use super::status_body;
use crate::http::{ApiError, ApiResult, cause, decode_body, json_response, nullable};
use crate::state::AppState;

pub(super) async fn list(State(state): State<AppState>) -> ApiResult {
    Ok(json_response(
        StatusCode::OK,
        &state.deps.registry.list_providers(),
    ))
}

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

    let Some(label) = fb_plugins::label_for_type(&provider_type) else {
        return Err(ApiError::bad_request(format!(
            "unknown provider type {provider_type:?}"
        )));
    };

    let rows = deps
        .store
        .list_providers()
        .await
        .map_err(|err| ApiError::internal("load providers", &err))?;
    if rows.iter().any(|row| row.provider_type == provider_type) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("provider type {provider_type:?} is already configured"),
        ));
    }
    if deps.registry.get_provider(label).is_ok() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("provider {label:?} already in use"),
        ));
    }

    let probe = fb_plugins::new_provider(&provider_type)
        .map_err(|err| ApiError::bad_request(err.to_string()))?;
    probe
        .init(req.config.clone())
        .await
        .map_err(|err| ApiError::bad_request(format!("invalid provider config: {err}")))?;
    if let Err(err) = probe.shutdown().await {
        tracing::warn!(provider_type = %provider_type, error = %err, "shut down the provider probe");
    }

    let config_json = serde_json::to_vec(&req.config)
        .map_err(|err| ApiError::internal("marshal config", &err))?;
    let sealed = secret_box
        .encrypt(&config_json)
        .map_err(|err| ApiError::internal("encrypt config", &err))?;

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
        return Err(ApiError::internal("save provider", &err));
    }
    if let Err(err) = deps.registry.add_stored_provider(&record, secret_box).await {
        return Err(match deps.store.delete_provider(&record.id).await {
            Ok(()) => ApiError::internal("register provider", &err),
            Err(rollback) => ApiError::internal(
                format!(
                    "register provider: {}; the saved row {} could not be removed",
                    cause(&err),
                    record.id
                ),
                &rollback,
            ),
        });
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

pub(super) async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let deps = &state.deps;
    let record = deps
        .store
        .get_provider(&id)
        .await
        .map_err(|err| ApiError::from_lookup(&err, "provider not found", "delete provider"))?;
    if let Err(err) = deps.store.delete_provider(&id).await {
        return Err(ApiError::internal("delete provider", &err));
    }
    deps.registry.unregister_provider_by_id(&id).await;
    Ok(json_response(
        StatusCode::OK,
        &status_body(&[("id", &record.id), ("status", "deleted")]),
    ))
}
