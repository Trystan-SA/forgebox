use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

fn text(body: &'static str) -> Response {
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        )],
        body,
    )
        .into_response()
}

pub(super) async fn healthz() -> Response {
    text("ok")
}

pub(super) async fn readyz() -> Response {
    text("ready")
}
