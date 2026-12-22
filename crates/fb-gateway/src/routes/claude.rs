use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use fb_engine::claude::ConnectError;
use serde::{Deserialize, Serialize};

use crate::http::{ApiError, ApiResult, decode_body, json_response};
use crate::routes::status_body;
use crate::routes::workbench::workbench;
use crate::state::{AppState, SignedIn};

#[derive(Serialize)]
struct SignIn {
    signed_in: bool,
}

#[derive(Serialize)]
struct Address {
    url: String,
}

#[derive(Default, Deserialize)]
struct Code {
    #[serde(default)]
    code: String,
}

#[derive(Default, Deserialize)]
struct Pasted {
    #[serde(default)]
    token: String,
}

fn refused(err: ConnectError) -> ApiError {
    match err {
        ConnectError::NoCode | ConnectError::NotAToken => ApiError::bad_request(err.to_string()),
        ConnectError::NoAttempt => ApiError::conflict(err.to_string()),
        ConnectError::Program(_) => {
            ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, err.to_string())
        }
        ConnectError::Workbench(cause) => ApiError::internal("failed to connect Claude", &cause),
    }
}

fn done() -> ApiResult {
    Ok(json_response(
        StatusCode::OK,
        &status_body(&[("status", "ok")]),
    ))
}

pub(super) async fn status(State(state): State<AppState>, SignedIn(caller): SignedIn) -> ApiResult {
    match workbench(&state)?.claude_signed_in(&caller.user_id).await {
        Ok(signed_in) => Ok(json_response(StatusCode::OK, &SignIn { signed_in })),
        Err(err) => Err(ApiError::internal(
            "failed to read the Claude sign-in",
            &err,
        )),
    }
}

pub(super) async fn start(State(state): State<AppState>, SignedIn(caller): SignedIn) -> ApiResult {
    let url = workbench(&state)?
        .claude_start(&caller.user_id)
        .await
        .map_err(refused)?;
    Ok(json_response(StatusCode::OK, &Address { url }))
}

pub(super) async fn finish(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    body: Bytes,
) -> ApiResult {
    let req: Code = decode_body(&body)?;
    workbench(&state)?
        .claude_finish(&caller.user_id, &req.code)
        .await
        .map_err(refused)?;
    done()
}

pub(super) async fn paste(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    body: Bytes,
) -> ApiResult {
    let req: Pasted = decode_body(&body)?;
    workbench(&state)?
        .claude_paste(&caller.user_id, &req.token)
        .await
        .map_err(refused)?;
    done()
}

pub(super) async fn disconnect(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
) -> ApiResult {
    match workbench(&state)?.claude_disconnect(&caller.user_id).await {
        Ok(()) => done(),
        Err(err) => Err(ApiError::internal("failed to disconnect Claude", &err)),
    }
}
