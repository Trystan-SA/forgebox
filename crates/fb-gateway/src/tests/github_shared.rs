use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::http::{Method, StatusCode};
use chrono::Utc;
use fb_github::{Account, Device, Repository, Secret, Sign};
use fb_storage::GitHubConnection;
use rstest::rstest;
use serde_json::{Value, json};

use super::fakes::{GitHubFailure, Options, Reply, TestApp};
use super::github::Logs;
use crate::SharedApp;

const ME: &str = "authenticated-user";
const BEARER: &str = "Bearer anything";
const CLIENT_ID: &str = "Iv23liShared";
const DEVICE_CODE: &str = "device-code-value";
const TOKEN: &str = "ghu_token_value";
const HIDDEN: [&str; 2] = [DEVICE_CODE, TOKEN];

fn secret_box() -> Arc<fb_crypto::SecretBox> {
    Arc::new(fb_crypto::SecretBox::new(&[7u8; 32]).unwrap())
}

fn shared() -> TestApp {
    TestApp::with(Options {
        secret_box: Some(secret_box()),
        shared_app: SharedApp::from_parts(CLIENT_ID, "forgebox"),
        ..Options::default()
    })
}

fn device() -> Device {
    Device {
        device_code: Secret::new(DEVICE_CODE),
        user_code: "WDJB-MJHT".to_owned(),
        verification_uri: "https://github.com/login/device".to_owned(),
        interval: 5,
        expires_in: 899,
    }
}

fn account() -> Account {
    Account {
        id: 99,
        login: "ana".to_owned(),
    }
}

fn repository(name: &str) -> Repository {
    Repository {
        name: name.to_owned(),
        address: format!("https://github.com/{name}.git"),
        private: true,
    }
}

fn stored(id: &str, github_id: i64, token: &str) -> GitHubConnection {
    GitHubConnection {
        id: id.to_owned(),
        github_id,
        login: format!("login-{id}"),
        token_sealed: secret_box().encrypt(token.as_bytes()).unwrap(),
        created_by: ME.to_owned(),
        created_at: Utc::now(),
    }
}

async fn call(app: &TestApp, method: Method, path: &str, body: Option<Value>) -> Reply {
    let body = body.map(|b| b.to_string());
    app.request(method, path, Some(BEARER), body.as_deref())
        .await
}

async fn get(app: &TestApp, path: &str) -> Reply {
    call(app, Method::GET, path, None).await
}

async fn started(app: &TestApp) -> String {
    app.github.lock().device = Some(Ok(device()));
    let reply = call(app, Method::POST, "/api/v1/github/device", None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    reply.json()["handle"].as_str().unwrap().to_owned()
}

async fn poll(app: &TestApp, handle: &str) -> Reply {
    call(
        app,
        Method::POST,
        "/api/v1/github/device/poll",
        Some(json!({"handle": handle})),
    )
    .await
}

fn assert_nothing_hidden(text: &str) {
    for hidden in HIDDEN {
        assert!(!text.contains(hidden), "{hidden} shown in: {text}");
    }
}

#[tokio::test]
async fn the_shared_app_is_available_with_the_page_where_accounts_are_picked() {
    let reply = get(&shared(), "/api/v1/github/shared").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.json(),
        json!({
            "available": true,
            "install_url": "https://github.com/apps/forgebox/installations/new"
        })
    );
}

#[tokio::test]
async fn without_the_shared_app_nothing_is_offered() {
    let reply = get(&TestApp::new(), "/api/v1/github/shared").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json(), json!({"available": false, "install_url": ""}));
}

#[tokio::test]
async fn the_sign_in_gives_the_code_to_enter_and_keeps_the_device_code_sealed() {
    let logs = Logs::default();
    let _guard = logs.capture();
    let app = shared();
    app.github.lock().device = Some(Ok(device()));

    let reply = call(&app, Method::POST, "/api/v1/github/device", None).await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    assert_eq!(body["user_code"], "WDJB-MJHT");
    assert_eq!(body["verification_uri"], "https://github.com/login/device");
    assert_eq!(body["interval"], 5);
    assert_eq!(body["expires_in"], 899);
    assert!(!body["handle"].as_str().unwrap().is_empty());
    assert_nothing_hidden(&reply.text());
    assert_nothing_hidden(&logs.text());
}

#[rstest]
#[case::not_available(
    false,
    true,
    StatusCode::CONFLICT,
    "the shared GitHub App is not available"
)]
#[case::no_key(
    true,
    false,
    StatusCode::SERVICE_UNAVAILABLE,
    "encryption key not configured"
)]
#[tokio::test]
async fn the_sign_in_needs_the_shared_app_and_the_key(
    #[case] available: bool,
    #[case] key: bool,
    #[case] status: StatusCode,
    #[case] message: &str,
) {
    let app = TestApp::with(Options {
        secret_box: key.then(secret_box),
        shared_app: available
            .then(|| SharedApp::from_parts(CLIENT_ID, "forgebox"))
            .flatten(),
        ..Options::default()
    });
    app.github.lock().device = Some(Ok(device()));

    let reply = call(&app, Method::POST, "/api/v1/github/device", None).await;

    assert_eq!(reply.status, status);
    assert_eq!(reply.error(), message);
}

#[tokio::test]
async fn a_sign_in_github_cannot_start_is_a_502() {
    let app = shared();
    app.github.lock().device = Some(Err(GitHubFailure::Status(503)));
    let reply = call(&app, Method::POST, "/api/v1/github/device", None).await;
    assert_eq!(reply.status, StatusCode::BAD_GATEWAY);
    assert_eq!(
        reply.error(),
        "GitHub request failed: GitHub answered 503 to fake call"
    );
}

#[rstest]
#[case::pending(Sign::Pending, "pending")]
#[case::slow_down(Sign::SlowDown, "slow_down")]
#[case::expired(Sign::Expired, "expired")]
#[case::denied(Sign::Denied, "denied")]
#[tokio::test]
async fn a_sign_in_not_finished_answers_its_status_and_stores_nothing(
    #[case] sign: Sign,
    #[case] status: &str,
) {
    let app = shared();
    let handle = started(&app).await;
    app.github.lock().signs = vec![Ok(sign)];

    let reply = poll(&app, &handle).await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(reply.json(), json!({"status": status}));
    assert_eq!(
        app.github.lock().polled,
        [(CLIENT_ID.to_owned(), DEVICE_CODE.to_owned())]
    );
    assert!(app.github_connections.lock().is_empty());
}

#[tokio::test]
async fn a_finished_sign_in_stores_the_token_sealed_and_returns_only_the_login() {
    let logs = Logs::default();
    let _guard = logs.capture();
    let app = shared();
    let handle = started(&app).await;
    {
        let mut github = app.github.lock();
        github.signs = vec![Ok(Sign::Token(Secret::new(TOKEN)))];
        github.account = Some(Ok(account()));
    }

    let reply = poll(&app, &handle).await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(reply.json(), json!({"status": "connected", "login": "ana"}));
    let connections = app.github_connections.lock().clone();
    assert_eq!(connections.len(), 1);
    assert_eq!(connections[0].github_id, 99);
    assert_eq!(connections[0].login, "ana");
    assert_eq!(connections[0].created_by, ME);
    assert_eq!(
        secret_box().decrypt(&connections[0].token_sealed).unwrap(),
        TOKEN.as_bytes()
    );
    assert_nothing_hidden(&reply.text());
    assert_nothing_hidden(&logs.text());
}

#[tokio::test]
async fn signing_in_with_the_same_account_again_keeps_one_connection() {
    let app = shared();
    for _ in 0..2 {
        let handle = started(&app).await;
        {
            let mut github = app.github.lock();
            github.signs = vec![Ok(Sign::Token(Secret::new(TOKEN)))];
            github.account = Some(Ok(account()));
        }
        assert_eq!(poll(&app, &handle).await.status, StatusCode::OK);
    }
    assert_eq!(app.github_connections.lock().len(), 1);
}

#[rstest]
#[case::status(GitHubFailure::Status(503), "GitHub answered 503 to fake call")]
#[case::refused(GitHubFailure::Device, "GitHub refused the sign-in")]
#[tokio::test]
async fn a_poll_github_cannot_answer_is_a_502_and_stores_nothing(
    #[case] failure: GitHubFailure,
    #[case] reason: &str,
) {
    let logs = Logs::default();
    let _guard = logs.capture();
    let app = shared();
    let handle = started(&app).await;
    app.github.lock().signs = vec![Err(failure)];

    let reply = poll(&app, &handle).await;

    assert_eq!(reply.status, StatusCode::BAD_GATEWAY);
    assert_eq!(reply.error(), format!("GitHub request failed: {reason}"));
    assert!(app.github_connections.lock().is_empty());
    assert_nothing_hidden(&reply.text());
    assert_nothing_hidden(&logs.text());
}

#[tokio::test]
async fn a_handle_past_its_lifetime_is_refused_before_any_call_to_github() {
    let app = shared();
    app.github.lock().device = Some(Ok(Device {
        expires_in: 0,
        ..device()
    }));
    let started = call(&app, Method::POST, "/api/v1/github/device", None).await;
    let handle = started.json()["handle"].as_str().unwrap().to_owned();

    let reply = poll(&app, &handle).await;

    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        reply.error(),
        "handle is not a current GitHub sign-in: it has expired"
    );
    assert!(app.github.lock().polled.is_empty());
}

#[rstest]
#[case::missing(json!({}))]
#[case::blank(json!({"handle": "  "}))]
#[tokio::test]
async fn a_poll_needs_a_handle(#[case] body: Value) {
    let app = shared();
    let reply = call(&app, Method::POST, "/api/v1/github/device/poll", Some(body)).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error(), "handle is required");
}

#[rstest]
#[case::forged("AAAA")]
#[case::plain_device_code(DEVICE_CODE)]
#[tokio::test]
async fn a_forged_handle_never_reaches_github(#[case] handle: &str) {
    let app = shared();
    let reply = poll(&app, handle).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert!(
        reply.error().starts_with(
            "handle is not a current GitHub sign-in: it was not sealed by this server: "
        ),
        "{}",
        reply.error()
    );
    assert_nothing_hidden(&reply.text());
    assert!(app.github.lock().polled.is_empty());
}

#[tokio::test]
async fn a_handle_sealed_with_another_key_is_refused() {
    let app = shared();
    let handle = started(&app).await;
    let other = TestApp::with(Options {
        secret_box: Some(Arc::new(fb_crypto::SecretBox::new(&[9u8; 32]).unwrap())),
        shared_app: SharedApp::from_parts(CLIENT_ID, "forgebox"),
        ..Options::default()
    });
    let reply = poll(&other, &handle).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        reply.error(),
        "handle is not a current GitHub sign-in: it was not sealed by this server: decrypt: message authentication failed"
    );
    assert!(other.github.lock().polled.is_empty());
}

#[tokio::test]
async fn a_token_whose_account_cannot_be_read_is_not_stored() {
    let logs = Logs::default();
    let _guard = logs.capture();
    let app = shared();
    let handle = started(&app).await;
    {
        let mut github = app.github.lock();
        github.signs = vec![Ok(Sign::Token(Secret::new(TOKEN)))];
        github.account = Some(Err(GitHubFailure::Status(401)));
    }

    let reply = poll(&app, &handle).await;

    assert_eq!(reply.status, StatusCode::BAD_GATEWAY);
    assert!(app.github_connections.lock().is_empty());
    assert_nothing_hidden(&reply.text());
    assert_nothing_hidden(&logs.text());
}

#[tokio::test]
async fn connections_are_listed_without_their_token_and_forgotten_once() {
    let app = shared();
    *app.github_connections.lock() = vec![stored("one", 1, TOKEN)];

    let listed = get(&app, "/api/v1/github/connections").await;
    assert_eq!(listed.status, StatusCode::OK);
    let body = listed.json();
    assert_eq!(body[0]["id"], "one");
    assert_eq!(body[0]["login"], "login-one");
    assert_eq!(body[0]["created_by"], ME);
    assert!(body[0].get("token_sealed").is_none());
    assert_nothing_hidden(&listed.text());

    let deleted = call(&app, Method::DELETE, "/api/v1/github/connections/one", None).await;
    assert_eq!(deleted.status, StatusCode::OK);
    assert_eq!(deleted.json(), json!({"status": "deleted"}));
    let again = call(&app, Method::DELETE, "/api/v1/github/connections/one", None).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
    assert_eq!(again.error(), "GitHub connection not found");
}

#[tokio::test]
async fn repositories_of_a_connection_are_listed_with_its_token() {
    let app = shared();
    *app.github_connections.lock() = vec![stored("one", 1, TOKEN)];
    app.github.lock().user_repositories.insert(
        TOKEN.to_owned(),
        Ok(vec![repository("acme/shop"), repository("acme/billing")]),
    );

    let reply = get(&app, "/api/v1/github/repositories").await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let names: Vec<String> = reply
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["acme/billing", "acme/shop"]);
}

#[tokio::test]
async fn two_connections_reaching_one_repository_list_it_once() {
    let app = shared();
    *app.github_connections.lock() = vec![stored("one", 1, TOKEN), stored("two", 2, "ghu_other")];
    {
        let mut github = app.github.lock();
        github
            .user_repositories
            .insert(TOKEN.to_owned(), Ok(vec![repository("acme/shop")]));
        github.user_repositories.insert(
            "ghu_other".to_owned(),
            Ok(vec![repository("acme/shop"), repository("acme/api")]),
        );
    }

    let reply = get(&app, "/api/v1/github/repositories").await;

    assert_eq!(reply.json().as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_connection_github_refuses_fails_the_listing_and_names_it() {
    let logs = Logs::default();
    let _guard = logs.capture();
    let app = shared();
    *app.github_connections.lock() = vec![stored("one", 1, TOKEN)];
    app.github
        .lock()
        .user_repositories
        .insert(TOKEN.to_owned(), Err(GitHubFailure::Status(401)));

    let reply = get(&app, "/api/v1/github/repositories").await;

    assert_eq!(reply.status, StatusCode::BAD_GATEWAY);
    assert_eq!(
        reply.error(),
        "GitHub request failed for login-one: GitHub answered 401 to fake call"
    );
    assert_nothing_hidden(&reply.text());
    assert_nothing_hidden(&logs.text());
}

#[tokio::test]
async fn a_token_sealed_with_another_key_is_not_sent_to_github() {
    let app = TestApp::with(Options {
        secret_box: Some(Arc::new(fb_crypto::SecretBox::new(&[9u8; 32]).unwrap())),
        ..Options::default()
    });
    *app.github_connections.lock() = vec![stored("one", 1, TOKEN)];

    let reply = get(&app, "/api/v1/github/repositories").await;

    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        reply.error(),
        "failed to open the GitHub connection of login-one: decrypt: message authentication failed"
    );
    assert!(app.github.lock().tokens.is_empty());
}

#[rstest]
#[case(
    Method::GET,
    "/api/v1/github/connections",
    "failed to list GitHub connections"
)]
#[case(
    Method::DELETE,
    "/api/v1/github/connections/one",
    "failed to delete GitHub connection"
)]
#[case(
    Method::GET,
    "/api/v1/github/repositories",
    "failed to list GitHub connections"
)]
#[tokio::test]
async fn a_store_failure_is_a_500(
    #[case] method: Method,
    #[case] path: &str,
    #[case] message: &str,
) {
    let app = shared();
    app.github_connections.fail.store(true, Ordering::SeqCst);
    let reply = call(&app, method, path, None).await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        reply.error(),
        format!("{message}: fake GitHub connection store: database is down")
    );
}

#[tokio::test]
async fn a_connection_that_cannot_be_stored_is_a_500() {
    let app = shared();
    let handle = started(&app).await;
    {
        let mut github = app.github.lock();
        github.signs = vec![Ok(Sign::Token(Secret::new(TOKEN)))];
        github.account = Some(Ok(account()));
    }
    app.github_connections.fail.store(true, Ordering::SeqCst);

    let reply = poll(&app, &handle).await;

    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        reply.error(),
        "failed to store the GitHub connection: fake GitHub connection store: database is down"
    );
    assert_nothing_hidden(&reply.text());
}
