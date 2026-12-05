//! Brain routes (specs 12.0.0). All answer 503 when the brain feature is
//! not configured.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate, Utc};
use fb_sdk::{
    BrainFile, BrainFileWithMeta, BrainGraph, DreamChange, DreamProposal, DreamProposalStatus,
};
use serde::Deserialize;

use super::status_body;
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::ports::BrainApi;
use crate::state::{AppState, Caller};

fn brain_api(state: &AppState) -> Result<Arc<dyn BrainApi>, ApiError> {
    state.deps.brain.clone().ok_or_else(|| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "brain feature not configured",
        )
    })
}

async fn brain_id(api: &Arc<dyn BrainApi>, agent_id: &str) -> Result<String, ApiError> {
    match api.get_or_create_brain(agent_id).await {
        Ok(brain) => Ok(brain.id),
        Err(err) => {
            tracing::error!(error = %err, agent_id, "failed to get brain");
            Err(ApiError::internal("failed to get brain"))
        }
    }
}

/// `GET /api/v1/agents/{id}/brain`.
pub(super) async fn get_brain(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let api = brain_api(&state)?;
    match api.get_or_create_brain(&id).await {
        Ok(brain) => Ok(json_response(StatusCode::OK, &brain)),
        Err(err) => {
            tracing::error!(error = %err, "failed to get brain");
            Err(ApiError::internal("failed to get brain"))
        }
    }
}

/// `GET /api/v1/agents/{id}/brain/files`.
pub(super) async fn list_files(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let api = brain_api(&state)?;
    let brain_id = brain_id(&api, &id).await?;
    match api.list_files(&brain_id).await {
        Ok(files) => Ok(json_response(StatusCode::OK, &files)),
        Err(err) => {
            tracing::error!(error = %err, "failed to list brain files");
            Err(ApiError::internal("failed to list files"))
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct CreateFile {
    #[serde(default, deserialize_with = "nullable")]
    title: String,
    #[serde(default, deserialize_with = "nullable")]
    content: String,
}

/// `POST /api/v1/agents/{id}/brain/files`.
pub(super) async fn create_file(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let api = brain_api(&state)?;
    let req: CreateFile = decode_body(&body)?;
    if req.title.is_empty() {
        return Err(ApiError::bad_request("title is required"));
    }
    let brain_id = brain_id(&api, &id).await?;
    match api
        .create_file(&brain_id, &req.title, &req.content, &caller.user_id)
        .await
    {
        Ok(file) => Ok(json_response(StatusCode::CREATED, &file)),
        Err(err) => {
            tracing::error!(error = %err, "failed to create brain file");
            Err(ApiError::internal("failed to create file"))
        }
    }
}

async fn fetch_file(api: &Arc<dyn BrainApi>, file_id: &str) -> Result<BrainFile, ApiError> {
    api.get_file(file_id).await.map_err(|err| {
        ApiError::from_lookup(
            &err,
            "get brain file",
            "file not found",
            "failed to get file",
        )
    })
}

/// `GET /api/v1/agents/{id}/brain/files/{fid}`.
pub(super) async fn get_file(
    State(state): State<AppState>,
    Path((_id, fid)): Path<(String, String)>,
) -> ApiResult {
    let api = brain_api(&state)?;
    Ok(json_response(
        StatusCode::OK,
        &fetch_file(&api, &fid).await?,
    ))
}

#[derive(Debug, Default, Deserialize)]
struct UpdateFile {
    title: Option<String>,
    content: Option<String>,
}

/// `PUT /api/v1/agents/{id}/brain/files/{fid}`.
pub(super) async fn update_file(
    State(state): State<AppState>,
    Path((_id, fid)): Path<(String, String)>,
    body: Bytes,
) -> ApiResult {
    let api = brain_api(&state)?;
    let req: UpdateFile = decode_body(&body)?;
    let existing = fetch_file(&api, &fid).await?;
    let title = req.title.unwrap_or(existing.title);
    let content = req.content.unwrap_or(existing.content);
    match api.update_file(&fid, &title, &content).await {
        Ok(file) => Ok(json_response(StatusCode::OK, &file)),
        Err(err) => {
            tracing::error!(error = %err, "failed to update brain file");
            Err(ApiError::internal("failed to update file"))
        }
    }
}

/// `DELETE /api/v1/agents/{id}/brain/files/{fid}`.
pub(super) async fn delete_file(
    State(state): State<AppState>,
    Path((_id, fid)): Path<(String, String)>,
) -> ApiResult {
    let api = brain_api(&state)?;
    match api.delete_file(&fid).await {
        Ok(()) => Ok(json_response(
            StatusCode::OK,
            &status_body(&[("status", "deleted")]),
        )),
        Err(err) => {
            tracing::error!(error = %err, "failed to delete brain file");
            Err(ApiError::internal("failed to delete file"))
        }
    }
}

/// The graph answered when it can neither be read nor computed: the Go
/// zero value, whose `computed_at` is year 1.
fn empty_graph(brain_id: &str) -> BrainGraph {
    let zero: DateTime<Utc> = NaiveDate::from_ymd_opt(1, 1, 1)
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map_or_else(DateTime::<Utc>::default, |d| d.and_utc());
    BrainGraph {
        brain_id: brain_id.to_owned(),
        clusters: Vec::new(),
        nodes: Vec::new(),
        links: Vec::new(),
        computed_at: zero,
    }
}

/// `GET /api/v1/agents/{id}/brain/graph`: the stored graph, computed on the
/// spot the first time so the user sees nodes on first visit.
pub(super) async fn get_graph(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let api = brain_api(&state)?;
    let brain_id = brain_id(&api, &id).await?;
    if let Ok(graph) = api.get_graph(&brain_id).await {
        return Ok(json_response(StatusCode::OK, &graph));
    }
    match api.compute_graph(&brain_id).await {
        Ok(graph) => Ok(json_response(StatusCode::OK, &graph)),
        Err(err) => {
            tracing::error!(error = %err, "failed to compute brain graph");
            Ok(json_response(StatusCode::OK, &empty_graph(&brain_id)))
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct Search {
    #[serde(default, deserialize_with = "nullable")]
    query: String,
    #[serde(default, deserialize_with = "nullable")]
    limit: i64,
}

/// `POST /api/v1/agents/{id}/brain/search`.
pub(super) async fn search(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let api = brain_api(&state)?;
    let req: Search = decode_body(&body)?;
    if req.query.is_empty() {
        return Err(ApiError::bad_request("query is required"));
    }
    let limit = if req.limit == 0 { 10 } else { req.limit };
    let brain_id = brain_id(&api, &id).await?;
    match api.search(&brain_id, &req.query, limit).await {
        Ok(results) => {
            let results: Vec<BrainFileWithMeta> = results;
            Ok(json_response(StatusCode::OK, &results))
        }
        Err(err) => {
            tracing::error!(error = %err, "brain search failed");
            Err(ApiError::internal("search failed"))
        }
    }
}

/// `GET /api/v1/agents/{id}/brain/dreams`.
pub(super) async fn list_dreams(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult {
    let api = brain_api(&state)?;
    let brain_id = brain_id(&api, &id).await?;
    match api.list_dream_proposals(&brain_id).await {
        Ok(proposals) => Ok(json_response(StatusCode::OK, &proposals)),
        Err(err) => {
            tracing::error!(error = %err, "failed to list dream proposals");
            Err(ApiError::internal("failed to list dreams"))
        }
    }
}

async fn fetch_dream(api: &Arc<dyn BrainApi>, id: &str) -> Result<DreamProposal, ApiError> {
    api.get_dream_proposal(id).await.map_err(|err| {
        ApiError::from_lookup(
            &err,
            "get dream proposal",
            "dream proposal not found",
            "failed to get dream proposal",
        )
    })
}

/// `GET /api/v1/agents/{id}/brain/dreams/{did}`.
pub(super) async fn get_dream(
    State(state): State<AppState>,
    Path((_id, did)): Path<(String, String)>,
) -> ApiResult {
    let api = brain_api(&state)?;
    Ok(json_response(
        StatusCode::OK,
        &fetch_dream(&api, &did).await?,
    ))
}

/// `POST /api/v1/agents/{id}/brain/dreams/{did}/approve`: applies the
/// proposed changes (each failure is logged and skipped, as in Go), then
/// marks the proposal approved.
pub(super) async fn approve_dream(
    State(state): State<AppState>,
    caller: Caller,
    Path((_id, did)): Path<(String, String)>,
) -> ApiResult {
    let api = brain_api(&state)?;
    let proposal = fetch_dream(&api, &did).await?;
    if proposal.status != DreamProposalStatus::Pending {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "proposal already resolved",
        ));
    }
    let changes = serde_json::from_str::<Option<Vec<DreamChange>>>(&proposal.changes)
        .map_err(|err| {
            tracing::error!(error = %err, "failed to parse dream changes");
            ApiError::internal("failed to parse dream changes")
        })?
        .unwrap_or_default();

    for change in &changes {
        match change.action.as_str() {
            "create" => {
                if let Err(err) = api
                    .create_file(
                        &proposal.brain_id,
                        &change.new_title,
                        &change.new_content,
                        "dream",
                    )
                    .await
                {
                    tracing::error!(error = %err, "dream apply: create failed");
                }
            }
            "edit" => {
                if let Err(err) = api
                    .update_file(&change.file_id, &change.new_title, &change.new_content)
                    .await
                {
                    tracing::error!(error = %err, "dream apply: edit failed");
                }
            }
            "delete" => {
                if let Err(err) = api.delete_file_in_store(&change.file_id).await {
                    tracing::error!(error = %err, "dream apply: delete failed");
                }
            }
            _ => {}
        }
    }

    if let Err(err) = api
        .update_dream_proposal_status(&did, DreamProposalStatus::Approved, &caller.user_id)
        .await
    {
        tracing::error!(error = %err, "failed to update dream status");
        return Err(ApiError::internal("failed to approve dream"));
    }
    Ok(json_response(
        StatusCode::OK,
        &status_body(&[("status", "approved")]),
    ))
}

/// `POST /api/v1/agents/{id}/brain/dreams/{did}/reject`.
pub(super) async fn reject_dream(
    State(state): State<AppState>,
    caller: Caller,
    Path((_id, did)): Path<(String, String)>,
) -> ApiResult {
    let api = brain_api(&state)?;
    match api
        .update_dream_proposal_status(&did, DreamProposalStatus::Rejected, &caller.user_id)
        .await
    {
        Ok(()) => Ok(json_response(
            StatusCode::OK,
            &status_body(&[("status", "rejected")]),
        )),
        Err(err) => {
            tracing::error!(error = %err, "failed to reject dream");
            Err(ApiError::internal("failed to reject dream"))
        }
    }
}
