use std::time::Instant;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use fb_sdk::UserRecord;
use serde::Deserialize;
use serde_json::json;

use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::setup_guard::Attempt;
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
struct Login {
    #[serde(default, deserialize_with = "nullable")]
    email: String,
    #[serde(default, deserialize_with = "nullable")]
    password: String,
}

pub(super) async fn login(State(state): State<AppState>, body: Bytes) -> ApiResult {
    let req: Login = decode_body(&body)?;
    if req.email.is_empty() || req.password.is_empty() {
        return Err(ApiError::bad_request("email and password are required"));
    }

    let user = state
        .deps
        .store
        .get_user_by_email(&req.email)
        .await
        .map_err(|err| match err {
            fb_sdk::Error::NotFound(_) => {
                ApiError::new(StatusCode::UNAUTHORIZED, "invalid email or password")
            }
            other => ApiError::internal("failed to log in", &other),
        })?;
    if user.disabled {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "account is disabled"));
    }
    let (hash, password) = (user.password_hash.clone(), req.password);
    let matches = tokio::task::spawn_blocking(move || fb_auth::check_password(&hash, &password))
        .await
        .map_err(|err| ApiError::internal("failed to log in", &err))?
        .map_err(|err| ApiError::internal("failed to log in", &err))?;
    if !matches {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "invalid email or password",
        ));
    }

    let token = generate_token().map_err(|err| ApiError::internal("failed to log in", &err))?;
    state
        .deps
        .accounts
        .sign_in(&user.id, &token)
        .await
        .map_err(|err| ApiError::internal("failed to log in", &*err))?;
    tracing::info!(user_id = %user.id, email = %user.email, "user logged in");
    Ok(json_response(
        StatusCode::OK,
        &json!({
            "token": token,
            "user": {
                "id": user.id,
                "name": user.name,
                "email": user.email,
                "role": user.role,
            },
        }),
    ))
}

fn generate_token() -> Result<String, getrandom::Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub(super) async fn setup_status(State(state): State<AppState>) -> ApiResult {
    match state.deps.store.count_users().await {
        Ok(count) => Ok(json_response(
            StatusCode::OK,
            &json!({ "setup_required": count == 0 }),
        )),
        Err(err) => Err(ApiError::internal("failed to check setup status", &err)),
    }
}

#[derive(Debug, Default, Deserialize)]
struct Setup {
    #[serde(default, deserialize_with = "nullable")]
    name: String,
    #[serde(default, deserialize_with = "nullable")]
    email: String,
    #[serde(default, deserialize_with = "nullable")]
    password: String,
    #[serde(default, deserialize_with = "nullable")]
    setup_password: String,
}

fn secrets_equal(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0));
    }
    diff == 0
}

fn locked_response(retry_after: std::time::Duration) -> Response {
    let mut response = json_response(
        StatusCode::TOO_MANY_REQUESTS,
        &json!({ "error": "too many failed setup attempts \u{2014} try again later" }),
    );
    response.headers_mut().insert(
        header::RETRY_AFTER,
        HeaderValue::from(retry_after.as_secs().max(1)),
    );
    response
}

async fn open_setup(state: &AppState) -> Result<String, Response> {
    let deps = &state.deps;
    let count =
        deps.store.count_users().await.map_err(|err| {
            ApiError::internal("failed to check user count", &err).into_response()
        })?;
    if count > 0 {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "setup already completed \u{2014} users exist",
        )
        .into_response());
    }
    let Some(setup_password) = deps.first_password.as_deref().filter(|p| !p.is_empty()) else {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "FORGEBOX_FIRST_PASSWORD not set \u{2014} cannot bootstrap",
        )
        .into_response());
    };

    if let Err(retry_after) = state.setup_guard.check(Instant::now()) {
        return Err(locked_response(retry_after));
    }
    Ok(setup_password.to_owned())
}

fn check_setup_password(state: &AppState, given: &str, expected: &str) -> Result<(), Response> {
    match state
        .setup_guard
        .attempt(Instant::now(), || secrets_equal(given, expected))
    {
        Attempt::Accepted => Ok(()),
        Attempt::Locked(retry_after) => Err(locked_response(retry_after)),
        Attempt::Wrong => {
            tracing::warn!("setup attempted with an invalid setup password");
            Err(ApiError::new(StatusCode::FORBIDDEN, "invalid setup password").into_response())
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct SetupVerify {
    #[serde(default, deserialize_with = "nullable")]
    setup_password: String,
}

pub(super) async fn setup_verify(State(state): State<AppState>, body: Bytes) -> ApiResult {
    let expected = match open_setup(&state).await {
        Ok(expected) => expected,
        Err(response) => return Ok(response),
    };
    let req: SetupVerify = decode_body(&body)?;
    if req.setup_password.is_empty() {
        return Err(ApiError::bad_request("setup_password is required"));
    }
    if let Err(response) = check_setup_password(&state, &req.setup_password, &expected) {
        return Ok(response);
    }
    Ok(json_response(StatusCode::OK, &json!({ "verified": true })))
}

pub(super) async fn setup(State(state): State<AppState>, body: Bytes) -> ApiResult {
    let deps = &state.deps;
    let setup_password = match open_setup(&state).await {
        Ok(expected) => expected,
        Err(response) => return Ok(response),
    };

    let req: Setup = decode_body(&body)?;
    if req.name.is_empty()
        || req.email.is_empty()
        || req.password.is_empty()
        || req.setup_password.is_empty()
    {
        return Err(ApiError::bad_request(
            "name, email, password, and setup_password are required",
        ));
    }
    if let Err(response) = check_setup_password(&state, &req.setup_password, &setup_password) {
        return Ok(response);
    }

    let password = req.password;
    let hash = tokio::task::spawn_blocking(move || fb_auth::hash_password(&password))
        .await
        .map_err(|err| ApiError::internal("failed to create account", &err))?
        .map_err(|err| ApiError::internal("failed to create account", &err))?;

    let user = UserRecord {
        id: uuid::Uuid::new_v4().to_string(),
        name: req.name,
        email: req.email,
        password_hash: hash,
        role: "admin".to_owned(),
        ..UserRecord::default()
    };
    if let Err(err) = deps.store.create_user(&user).await {
        return Err(ApiError::internal("failed to create account", &err));
    }
    tracing::info!(user_id = %user.id, email = %user.email, "first admin account created via /api/v1/setup");
    Ok(json_response(
        StatusCode::CREATED,
        &json!({
            "id": user.id,
            "name": user.name,
            "email": user.email,
            "role": user.role,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_equal_compares_whole_values() {
        assert!(secrets_equal("abc", "abc"));
        assert!(!secrets_equal("abc", "abd"));
        assert!(!secrets_equal("abc", "abcd"));
        assert!(!secrets_equal("", "a"));
        assert!(secrets_equal("", ""));
    }

    #[test]
    fn tokens_are_64_hex_chars() {
        let token = generate_token().unwrap();
        assert_eq!(token.len(), 64);
        assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(token, generate_token().unwrap());
    }
}
