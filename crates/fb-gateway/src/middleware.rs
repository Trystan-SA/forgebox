//! The Go `middleware` wrapper: permissive CORS on every response, `OPTIONS`
//! answered 200, one debug line per request, plus the plain-text 404 and 405
//! bodies of Go's `ServeMux`.

use std::net::SocketAddr;
use std::time::Instant;

use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::state::AppState;

fn set_cors(response: &mut Response) {
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, PUT, DELETE, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Content-Type, Authorization"),
    );
}

/// What `http.Error` writes: the message and a newline, as plain text.
fn plain_error(status: StatusCode, text: &'static str) -> Response {
    let mut response = (status, format!("{text}\n")).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

/// Fallback for requests no route and no dashboard file matches.
pub(crate) async fn not_found(State(state): State<AppState>, request: Request) -> Response {
    let path = request.uri().path();
    let is_read = matches!(*request.method(), Method::GET | Method::HEAD);
    if is_read
        && !path.starts_with("/api/")
        && let Some(dashboard) = &state.deps.dashboard
        && let Some(response) = dashboard.respond(path).await
    {
        return response;
    }
    plain_error(StatusCode::NOT_FOUND, "404 page not found")
}

/// CORS, `OPTIONS`, Go-style 405 bodies, request logging.
pub(crate) async fn wrap(request: Request, next: Next) -> Response {
    let start = Instant::now();
    let method = request.method().clone();
    let path = crate::preview::redacted(request.uri().path());
    let remote = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(addr)| addr.to_string())
        .unwrap_or_default();

    let mut response = if method == Method::OPTIONS {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::OK;
        response
    } else {
        let response = next.run(request).await;
        if response.status() == StatusCode::METHOD_NOT_ALLOWED
            && !response.headers().contains_key(header::CONTENT_TYPE)
        {
            let allow = response.headers().get(header::ALLOW).cloned();
            let mut replaced = plain_error(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed");
            if let Some(allow) = allow {
                replaced.headers_mut().insert(header::ALLOW, allow);
            }
            replaced
        } else {
            response
        }
    };
    set_cors(&mut response);

    tracing::debug!(
        method = %method,
        path = %path,
        duration_ms = start.elapsed().as_millis(),
        remote = %remote,
        "request"
    );
    response
}
