use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use fb_sdk::SessionFilter;
use serde::Deserialize;

use super::status_body;
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::state::{AppState, Caller};

/// `GET /api/v1/sessions`.
pub(super) async fn list(State(state): State<AppState>, caller: Caller) -> ApiResult {
    let filter = SessionFilter {
        user_id: Some(caller.user_id),
        limit: 50,
        ..SessionFilter::default()
    };
    match state.deps.store.list_sessions(&filter).await {
        Ok(sessions) => Ok(json_response(StatusCode::OK, &sessions)),
        Err(err) => {
            tracing::error!(error = %err, "list sessions");
            Err(ApiError::internal("failed to list sessions"))
        }
    }
}

/// `GET /api/v1/sessions/{id}`.
pub(super) async fn get_one(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    match state.deps.store.get_session(&id).await {
        Ok(session) => Ok(json_response(StatusCode::OK, &session)),
        Err(err) => Err(ApiError::from_lookup(
            &err,
            "get session",
            "session not found",
            "failed to get session",
        )),
    }
}

#[derive(Debug, Default, Deserialize)]
struct SendMessage {
    #[serde(default, deserialize_with = "nullable")]
    #[allow(dead_code)]
    text: String,
}

/// `POST /api/v1/sessions/{id}/message`. A stub in Go: the body is checked,
/// nothing is sent.
pub(super) async fn send_message(Path(_id): Path<String>, body: Bytes) -> ApiResult {
    let _req: SendMessage = decode_body(&body)?;
    Ok(json_response(
        StatusCode::ACCEPTED,
        &status_body(&[("status", "sent")]),
    ))
}
