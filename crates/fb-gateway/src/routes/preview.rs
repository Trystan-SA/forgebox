use std::sync::LazyLock;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::header::{
    AUTHORIZATION, CONTENT_LENGTH, CONTENT_SECURITY_POLICY, COOKIE, HOST, REFERRER_POLICY,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::Response;
use chrono::Utc;
use fb_storage::workbench::Session;
use fb_workbench::State as SessionState;

use crate::http::ApiError;
use crate::preview;
use crate::state::{ANONYMOUS, AppState, Caller};

const TIMEOUT: Duration = Duration::from_secs(60);
pub(crate) const MAX_BODY: usize = 16 * 1024 * 1024;
const DROPPED: [&str; 5] = [
    "set-cookie",
    "referrer-policy",
    "clear-site-data",
    "strict-transport-security",
    "alt-svc",
];
const SANDBOX_POLICY: &str = "sandbox allow-scripts allow-forms";
const HOP_BY_HOP: [&str; 8] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
];

static CLIENT: LazyLock<Result<reqwest::Client, reqwest::Error>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(TIMEOUT)
        .build()
});

pub(super) async fn root(
    State(state): State<AppState>,
    Path(id): Path<String>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    forward(state, id, method, uri, headers, body).await
}

pub(super) async fn nested(
    State(state): State<AppState>,
    Path((id, _)): Path<(String, String)>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    forward(state, id, method, uri, headers, body).await
}

fn unauthorized() -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, "invalid token")
}

fn not_found() -> ApiError {
    ApiError::not_found("preview not found")
}

async fn who(
    state: &AppState,
    id: &str,
    headers: &HeaderMap,
    token: Option<&str>,
) -> Result<String, ApiError> {
    let authorization = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok());
    let caller = Caller::resolve(authorization, state.deps.task_tokens.as_ref()).await?;
    if caller.user_id != ANONYMOUS {
        return Ok(caller.user_id);
    }
    let secret = state.deps.secret_box.as_ref().ok_or_else(unauthorized)?;
    token
        .and_then(|token| preview::open(secret, token, id, Utc::now()))
        .ok_or_else(unauthorized)
}

async fn reachable(state: &AppState, id: &str, user: &str) -> Result<(Session, u16), ApiError> {
    let api = state.deps.workbench.as_ref().ok_or_else(not_found)?;
    let session = api
        .session(id)
        .await
        .map_err(|err| {
            tracing::error!(error = %err, "failed to get the session");
            ApiError::internal("failed to get the session")
        })?
        .filter(|s| s.state == SessionState::Ready)
        .ok_or_else(not_found)?;
    let port = session.preview_port.ok_or_else(not_found)?;
    let unit = state
        .deps
        .work
        .get_unit(&session.unit_id)
        .await
        .map_err(|err| {
            tracing::error!(error = %err, "failed to get the unit of work");
            ApiError::internal("failed to get the unit of work")
        })?;
    if !unit.is_some_and(|unit| unit.on_workbench_of(user)) {
        return Err(not_found());
    }
    Ok((session, port))
}

fn forwarded(name: &HeaderName) -> bool {
    name != HOST
        && name != AUTHORIZATION
        && name != COOKIE
        && name != CONTENT_LENGTH
        && name != "upgrade"
        && !HOP_BY_HOP.contains(&name.as_str())
}

async fn forward(
    state: AppState,
    id: String,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let after = uri
        .path()
        .strip_prefix(&preview::path(&id))
        .unwrap_or_default();
    let (token, rest) = preview::split_token(after.strip_prefix('/').unwrap_or(after));
    let user = who(&state, &id, &headers, token).await?;
    let (session, port) = reachable(&state, &id, &user).await?;
    let api = state.deps.workbench.as_ref().ok_or_else(not_found)?;
    let address = api.address(&session, port).await.map_err(|err| {
        tracing::warn!(error = %err, "preview: no address");
        ApiError::new(StatusCode::BAD_GATEWAY, "the project is not reachable")
    })?;

    let mut url = format!("http://{address}/{rest}");
    if let Some(query) = uri.query() {
        url.push('?');
        url.push_str(query);
    }
    let client = CLIENT.as_ref().map_err(|err| {
        tracing::error!(error = %err, "preview: the HTTP client cannot be built");
        ApiError::internal("the preview is unavailable")
    })?;
    let mut request = client.request(method, url).body(body);
    for (name, value) in &headers {
        if forwarded(name) {
            request = request.header(name, value);
        }
    }
    let upstream = request.send().await.map_err(|err| {
        tracing::warn!(error = %err, "preview: upstream failed");
        ApiError::new(StatusCode::BAD_GATEWAY, "the project did not answer")
    })?;

    let status = upstream.status();
    let upstream_headers = upstream.headers().clone();
    let mut upstream = upstream;
    let mut bytes = Vec::new();
    while let Some(chunk) = upstream.chunk().await.map_err(|err| {
        tracing::warn!(error = %err, "preview: upstream body failed");
        ApiError::new(StatusCode::BAD_GATEWAY, "the project did not answer")
    })? {
        if bytes.len() + chunk.len() > MAX_BODY {
            tracing::warn!("preview: upstream body over the cap");
            return Err(ApiError::new(
                StatusCode::BAD_GATEWAY,
                "the project's answer is too large",
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    for (name, value) in &upstream_headers {
        if forwarded(name) && !DROPPED.contains(&name.as_str()) {
            headers.append(name, value.clone());
        }
    }
    headers.append(
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(SANDBOX_POLICY),
    );
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    Ok(response)
}
