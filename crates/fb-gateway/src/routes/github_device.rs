use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use fb_crypto::SecretBox;
use fb_github::{Secret, Sign};
use fb_storage::GitHubConnection;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::status_body;
use crate::http::{ApiError, ApiResult, cause, decode_body, json_response, nullable};
use crate::state::{AppState, Manager, SharedApp};

const NOT_FOUND: &str = "GitHub connection not found";
const NO_KEY: &str = "encryption key not configured";
const NOT_SHARED: &str = "the shared GitHub App is not available";
const BAD_HANDLE: &str = "handle is not a current GitHub sign-in";
const UPSTREAM: &str = "GitHub request failed";

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

pub(super) fn seal_handle(
    secret_box: &SecretBox,
    device_code: &Secret,
    expires_in: u64,
    now: u64,
) -> Result<String, fb_crypto::Error> {
    let plain = format!(
        "{}:{}",
        now.saturating_add(expires_in),
        device_code.expose()
    );
    secret_box.encrypt(plain.as_bytes())
}

#[derive(Debug, thiserror::Error)]
pub(super) enum HandleRefused {
    #[error("it was not sealed by this server: {0}")]
    Sealed(#[source] fb_crypto::Error),
    #[error("it does not hold an expiry and a device code")]
    Shape,
    #[error("it has expired")]
    Expired,
}

pub(super) fn open_handle(
    secret_box: &SecretBox,
    handle: &str,
    now: u64,
) -> Result<Secret, HandleRefused> {
    let plain = secret_box.decrypt(handle).map_err(HandleRefused::Sealed)?;
    let plain = String::from_utf8(plain).map_err(|_| HandleRefused::Shape)?;
    let (expires_at, device_code) = plain.split_once(':').ok_or(HandleRefused::Shape)?;
    let expires_at: u64 = expires_at.parse().map_err(|_| HandleRefused::Shape)?;
    if device_code.is_empty() {
        return Err(HandleRefused::Shape);
    }
    if now >= expires_at {
        return Err(HandleRefused::Expired);
    }
    Ok(Secret::new(device_code))
}

fn secret_box(state: &AppState) -> Result<&SecretBox, ApiError> {
    state
        .deps
        .secret_box
        .as_deref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, NO_KEY))
}

fn shared(state: &AppState) -> Result<&SharedApp, ApiError> {
    state
        .deps
        .shared_app
        .as_ref()
        .ok_or_else(|| ApiError::conflict(NOT_SHARED))
}

#[derive(Serialize)]
struct SharedView {
    available: bool,
    install_url: String,
}

pub(super) async fn shared_status(State(state): State<AppState>, _manager: Manager) -> ApiResult {
    let view = match &state.deps.shared_app {
        Some(app) => SharedView {
            available: true,
            install_url: app.install_url(),
        },
        None => SharedView {
            available: false,
            install_url: String::new(),
        },
    };
    Ok(json_response(StatusCode::OK, &view))
}

pub(super) async fn start(State(state): State<AppState>, _manager: Manager) -> ApiResult {
    let secret_box = secret_box(&state)?;
    let app = shared(&state)?;
    let device = state
        .deps
        .github
        .start_device(&app.client_id)
        .await
        .map_err(|err| ApiError::bad_gateway(UPSTREAM, &err))?;
    let handle = seal_handle(secret_box, &device.device_code, device.expires_in, now())
        .map_err(|err| ApiError::internal("failed to start the GitHub sign-in", &err))?;
    Ok(json_response(
        StatusCode::OK,
        &json!({
            "handle": handle,
            "user_code": device.user_code,
            "verification_uri": device.verification_uri,
            "interval": device.interval,
            "expires_in": device.expires_in,
        }),
    ))
}

#[derive(Debug, Default, Deserialize)]
struct Poll {
    #[serde(default, deserialize_with = "nullable")]
    handle: String,
}

pub(super) async fn poll(
    State(state): State<AppState>,
    Manager(caller): Manager,
    body: Bytes,
) -> ApiResult {
    let secret_box = secret_box(&state)?;
    let app = shared(&state)?;
    let req: Poll = decode_body(&body)?;
    if req.handle.trim().is_empty() {
        return Err(ApiError::bad_request("handle is required"));
    }
    let device_code = open_handle(secret_box, req.handle.trim(), now())
        .map_err(|refused| ApiError::bad_request(format!("{BAD_HANDLE}: {}", cause(&refused))))?;
    let sign = state
        .deps
        .github
        .poll_device(&app.client_id, &device_code)
        .await
        .map_err(|err| ApiError::bad_gateway(UPSTREAM, &err))?;
    let status = match sign {
        Sign::Pending => "pending",
        Sign::SlowDown => "slow_down",
        Sign::Expired => "expired",
        Sign::Denied => "denied",
        Sign::Token(token) => return connect(&state, secret_box, &caller, &token).await,
    };
    Ok(json_response(StatusCode::OK, &json!({ "status": status })))
}

async fn connect(
    state: &AppState,
    secret_box: &SecretBox,
    caller: &crate::state::Caller,
    token: &Secret,
) -> ApiResult {
    let account = state
        .deps
        .github
        .account(token)
        .await
        .map_err(|err| ApiError::bad_gateway(UPSTREAM, &err))?;
    let token_sealed = secret_box
        .encrypt(token.expose().as_bytes())
        .map_err(|err| ApiError::internal("failed to store the GitHub connection", &err))?;
    let connection = GitHubConnection {
        id: uuid::Uuid::new_v4().to_string(),
        github_id: account.id,
        login: account.login.clone(),
        token_sealed,
        created_by: caller.user_id.clone(),
        created_at: Utc::now(),
    };
    state
        .deps
        .github_connections
        .save_github_connection(&connection)
        .await
        .map_err(|err| ApiError::internal("failed to store the GitHub connection", &err))?;
    Ok(json_response(
        StatusCode::OK,
        &json!({ "status": "connected", "login": account.login }),
    ))
}

#[derive(Serialize)]
struct ConnectionView<'a> {
    id: &'a str,
    login: &'a str,
    created_by: &'a str,
    created_at: DateTime<Utc>,
}

pub(super) async fn list(State(state): State<AppState>, _manager: Manager) -> ApiResult {
    match state
        .deps
        .github_connections
        .list_github_connections()
        .await
    {
        Ok(connections) => {
            let views: Vec<ConnectionView<'_>> = connections
                .iter()
                .map(|c| ConnectionView {
                    id: &c.id,
                    login: &c.login,
                    created_by: &c.created_by,
                    created_at: c.created_at,
                })
                .collect();
            Ok(json_response(StatusCode::OK, &views))
        }
        Err(err) => Err(ApiError::internal(
            "failed to list GitHub connections",
            &err,
        )),
    }
}

pub(super) async fn remove(
    State(state): State<AppState>,
    _manager: Manager,
    Path(id): Path<String>,
) -> ApiResult {
    match state
        .deps
        .github_connections
        .delete_github_connection(&id)
        .await
    {
        Ok(true) => Ok(json_response(
            StatusCode::OK,
            &status_body(&[("status", "deleted")]),
        )),
        Ok(false) => Err(ApiError::not_found(NOT_FOUND)),
        Err(err) => Err(ApiError::internal(
            "failed to delete GitHub connection",
            &err,
        )),
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn secret_box() -> SecretBox {
        SecretBox::new(&[7u8; 32]).unwrap()
    }

    #[test]
    fn a_handle_opens_to_its_device_code_until_it_expires() {
        let secrets = secret_box();
        let handle = seal_handle(&secrets, &Secret::new("dev:code"), 900, 1_000).unwrap();
        assert!(!handle.contains("dev"));
        for at in [1_000, 1_899] {
            let opened = open_handle(&secrets, &handle, at).unwrap();
            assert_eq!(opened.expose(), "dev:code", "{at}");
        }
        for at in [1_900, 5_000] {
            let refused = open_handle(&secrets, &handle, at).unwrap_err();
            assert!(
                matches!(refused, HandleRefused::Expired),
                "{at}: {refused:?}"
            );
            assert_eq!(refused.to_string(), "it has expired");
        }
    }

    #[rstest]
    #[case::empty("")]
    #[case::not_sealed("1900:dev-code")]
    #[case::garbage("AAAA")]
    fn a_handle_that_was_not_sealed_here_does_not_open(#[case] handle: &str) {
        let refused = open_handle(&secret_box(), handle, 1_000).unwrap_err();
        assert!(matches!(refused, HandleRefused::Sealed(_)), "{refused:?}");
        assert!(
            refused
                .to_string()
                .starts_with("it was not sealed by this server: "),
            "{refused}"
        );
    }

    #[test]
    fn a_handle_sealed_with_another_key_does_not_open() {
        let handle = seal_handle(&secret_box(), &Secret::new("dev-code"), 900, 1_000).unwrap();
        let other = SecretBox::new(&[8u8; 32]).unwrap();
        let refused = open_handle(&other, &handle, 1_000).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "it was not sealed by this server: decrypt: message authentication failed"
        );
    }

    #[rstest]
    #[case::no_expiry("dev-code")]
    #[case::bad_expiry("soon:dev-code")]
    #[case::no_code("1900:")]
    fn a_sealed_text_of_another_shape_does_not_open(#[case] plain: &str) {
        let secrets = secret_box();
        let handle = secrets.encrypt(plain.as_bytes()).unwrap();
        let refused = open_handle(&secrets, &handle, 1_000).unwrap_err();
        assert!(matches!(refused, HandleRefused::Shape), "{refused:?}");
        assert_eq!(
            refused.to_string(),
            "it does not hold an expiry and a device code"
        );
    }
}
