use std::sync::LazyLock;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::header::{AUTHORIZATION, CONTENT_LENGTH, COOKIE, HOST, LOCATION, SET_COOKIE};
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
    forward(state, id, String::new(), method, uri, headers, body).await
}

pub(super) async fn nested(
    State(state): State<AppState>,
    Path((id, rest)): Path<(String, String)>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    forward(state, id, rest, method, uri, headers, body).await
}

fn unauthorized() -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, "invalid token")
}

fn not_found() -> ApiError {
    ApiError::not_found("preview not found")
}

fn split_access(query: &str) -> (Option<&str>, String) {
    let mut access = None;
    let mut kept = Vec::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        match pair.strip_prefix("access=") {
            Some(token) => access = Some(token),
            None => kept.push(pair),
        }
    }
    (access, kept.join("&"))
}

fn exchange(
    state: &AppState,
    id: &str,
    rest: &str,
    token: &str,
    remaining: &str,
) -> Result<Response, ApiError> {
    let secret = state.deps.secret_box.as_ref().ok_or_else(unauthorized)?;
    let now = Utc::now();
    let user = preview::open(secret, token, id, now).ok_or_else(unauthorized)?;
    let cookie = preview::seal(secret, id, &user, preview::cookie_ttl(), now)
        .map_err(|_| ApiError::internal("failed to seal a preview token"))?;
    let mut location = format!("{}/{rest}", preview::path(id));
    if !remaining.is_empty() {
        location.push('?');
        location.push_str(remaining);
    }
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::FOUND;
    let headers = response.headers_mut();
    headers.insert(
        LOCATION,
        HeaderValue::from_str(&location).map_err(|_| ApiError::internal("bad location"))?,
    );
    headers.insert(
        SET_COOKIE,
        HeaderValue::from_str(&preview::set_cookie(id, &cookie))
            .map_err(|_| ApiError::internal("bad cookie"))?,
    );
    Ok(response)
}

async fn who(state: &AppState, id: &str, headers: &HeaderMap) -> Result<String, ApiError> {
    let authorization = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok());
    let caller = Caller::resolve(authorization, state.deps.task_tokens.as_ref()).await?;
    if caller.user_id != ANONYMOUS {
        return Ok(caller.user_id);
    }
    let secret = state.deps.secret_box.as_ref().ok_or_else(unauthorized)?;
    headers
        .get(COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(preview::from_cookie_header)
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
    rest: String,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let (access, remaining) = split_access(uri.query().unwrap_or_default());
    if let Some(token) = access {
        return exchange(&state, &id, &rest, token, &remaining);
    }
    let user = who(&state, &id, &headers).await?;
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
    for (name, value) in &upstream_headers {
        if forwarded(name) && name != SET_COOKIE {
            response.headers_mut().append(name, value.clone());
        }
    }
    Ok(response)
}
