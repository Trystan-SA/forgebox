use axum::http::{Method, StatusCode};
use fb_workbench::State;
use rstest::rstest;
use serde_json::{Value, json};

use super::commands::{app_of, worker};
const BEARER: &str = "Bearer anything";

const BASE: &str = "/api/v1/workbench/claude";

#[rstest]
#[case(Method::POST, "/sign-in", json!({}), StatusCode::OK)]
#[case(Method::POST, "/sign-in/code", json!({"code": "abc"}), StatusCode::OK)]
#[case(Method::POST, "/sign-in/code", json!({}), StatusCode::BAD_REQUEST)]
#[case(Method::POST, "/sign-in/code", json!({"code": "late"}), StatusCode::CONFLICT)]
#[case(Method::PUT, "/token", json!({"token": "sk-ant-oat01-a"}), StatusCode::OK)]
#[case(Method::PUT, "/token", json!({"token": "nope"}), StatusCode::BAD_REQUEST)]
#[case(Method::DELETE, "/token", json!({}), StatusCode::OK)]
#[tokio::test]
async fn a_person_connects_and_disconnects_claude(
    #[case] method: Method,
    #[case] path: &str,
    #[case] body: Value,
    #[case] status: StatusCode,
) {
    let app = app_of(Some(worker(State::Ready)), Vec::new());
    let reply = app
        .request(
            method,
            &format!("{BASE}{path}"),
            Some(BEARER),
            Some(&body.to_string()),
        )
        .await;
    assert_eq!(reply.status, status, "{}", reply.text());
}

#[rstest]
#[case(Method::POST, "/sign-in")]
#[case(Method::POST, "/sign-in/code")]
#[case(Method::PUT, "/token")]
#[case(Method::DELETE, "/token")]
#[case(Method::GET, "/sign-in")]
#[tokio::test]
async fn only_a_signed_in_person_touches_their_claude(#[case] method: Method, #[case] path: &str) {
    let app = app_of(Some(worker(State::Ready)), Vec::new());
    let reply = app
        .request(method, &format!("{BASE}{path}"), None, Some("{}"))
        .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}
