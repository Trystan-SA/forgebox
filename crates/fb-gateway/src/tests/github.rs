use std::io;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use axum::http::{Method, StatusCode};
use chrono::{Duration, Utc};
use fb_github::{Conversion, Repository, Secret};
use fb_storage::GitHubApp;
use rstest::rstest;
use serde_json::{Value, json};
use tracing_subscriber::fmt::MakeWriter;

use super::fakes::{GitHubFailure, Options, Reply, TestApp};

const ME: &str = "authenticated-user";
const BEARER: &str = "Bearer anything";
const CODE: &str = "a1B2-c3_D4";
const CLIENT_ID: &str = "Iv23liClientId";
const PEM: &str = "-----BEGIN RSA PRIVATE KEY-----\npem-value\n-----END RSA PRIVATE KEY-----\n";
const CLIENT_SECRET: &str = "client-secret-value";
const WEBHOOK_SECRET: &str = "webhook-secret-value";
const HIDDEN: [&str; 4] = [CLIENT_ID, "pem-value", CLIENT_SECRET, WEBHOOK_SECRET];

#[derive(Clone, Default)]
pub(super) struct Logs(Arc<Mutex<Vec<u8>>>);

impl Logs {
    pub(super) fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }

    pub(super) fn capture(&self) -> tracing::subscriber::DefaultGuard {
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(self.clone())
            .finish();
        tracing::subscriber::set_default(subscriber)
    }
}

impl io::Write for Logs {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Logs {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

fn secret_box() -> Arc<fb_crypto::SecretBox> {
    Arc::new(fb_crypto::SecretBox::new(&[7u8; 32]).unwrap())
}

fn with_key() -> TestApp {
    TestApp::with(Options {
        secret_box: Some(secret_box()),
        ..Options::default()
    })
}

fn conversion(webhook_secret: Option<&str>) -> Conversion {
    Conversion {
        app_id: 4242,
        slug: "forgebox-ab12cd".to_owned(),
        name: "ForgeBox-ab12cd".to_owned(),
        owner: "acme".to_owned(),
        client_id: CLIENT_ID.to_owned(),
        html_url: "https://github.com/apps/forgebox-ab12cd".to_owned(),
        client_secret: Secret::new(CLIENT_SECRET),
        webhook_secret: webhook_secret.map(Secret::new),
        pem: Secret::new(PEM),
    }
}

fn stored(id: &str, app_id: i64, client_id: &str, pem: &str) -> GitHubApp {
    let secrets = secret_box();
    GitHubApp {
        id: id.to_owned(),
        app_id,
        slug: format!("forgebox-{id}"),
        name: format!("ForgeBox-{id}"),
        owner: format!("owner-{id}"),
        client_id: client_id.to_owned(),
        html_url: format!("https://github.com/apps/forgebox-{id}"),
        pem_sealed: secrets.encrypt(pem.as_bytes()).unwrap(),
        client_secret_sealed: secrets.encrypt(CLIENT_SECRET.as_bytes()).unwrap(),
        webhook_secret_sealed: String::new(),
        created_by: ME.to_owned(),
        created_at: Utc::now() - Duration::minutes(app_id),
    }
}

fn repository(name: &str, private: bool) -> Repository {
    Repository {
        name: name.to_owned(),
        address: format!("https://github.com/{name}.git"),
        private,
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

async fn connect(app: &TestApp, body: Value) -> Reply {
    call(app, Method::POST, "/api/v1/github/apps", Some(body)).await
}

fn keys(value: &Value) -> Vec<String> {
    let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    keys
}

fn assert_nothing_hidden(text: &str) {
    for hidden in HIDDEN {
        assert!(!text.contains(hidden), "{hidden} shown in: {text}");
    }
}

#[tokio::test]
async fn no_app_is_an_empty_list() {
    let app = TestApp::new();
    let reply = get(&app, "/api/v1/github/apps").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json(), json!([]));
}

#[rstest]
#[case::with_webhook_secret(Some(WEBHOOK_SECRET))]
#[case::without_webhook_secret(None)]
#[tokio::test]
async fn a_code_becomes_a_stored_app_and_no_secret_leaves(#[case] webhook_secret: Option<&str>) {
    let logs = Logs::default();
    let _guard = logs.capture();
    let app = with_key();
    app.github.lock().conversion = Some(Ok(conversion(webhook_secret)));

    let reply = connect(&app, json!({"code": format!("  {CODE} ")})).await;

    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    let created = reply.json();
    assert_eq!(
        keys(&created),
        [
            "created_at",
            "created_by",
            "id",
            "install_url",
            "name",
            "owner",
            "slug",
            "url"
        ]
    );
    assert_eq!(created["name"], "ForgeBox-ab12cd");
    assert_eq!(created["slug"], "forgebox-ab12cd");
    assert_eq!(created["owner"], "acme");
    assert_eq!(created["url"], "https://github.com/apps/forgebox-ab12cd");
    assert_eq!(
        created["install_url"],
        "https://github.com/apps/forgebox-ab12cd/installations/new"
    );
    assert_eq!(created["created_by"], ME);
    assert_eq!(app.github.lock().codes, [CODE]);

    let apps = app.github_apps.lock().clone();
    assert_eq!(apps.len(), 1);
    let saved = &apps[0];
    assert_eq!(saved.id, created["id"].as_str().unwrap());
    assert_eq!(saved.app_id, 4242);
    assert_eq!(saved.client_id, CLIENT_ID);
    let secrets = secret_box();
    assert_eq!(secrets.decrypt(&saved.pem_sealed).unwrap(), PEM.as_bytes());
    assert_eq!(
        secrets.decrypt(&saved.client_secret_sealed).unwrap(),
        CLIENT_SECRET.as_bytes()
    );
    match webhook_secret {
        Some(secret) => assert_eq!(
            secrets.decrypt(&saved.webhook_secret_sealed).unwrap(),
            secret.as_bytes()
        ),
        None => assert_eq!(saved.webhook_secret_sealed, ""),
    }
    for sealed in [
        &saved.pem_sealed,
        &saved.client_secret_sealed,
        &saved.webhook_secret_sealed,
    ] {
        assert_nothing_hidden(sealed);
    }

    let listed = get(&app, "/api/v1/github/apps").await;
    assert_eq!(listed.json(), json!([created]));
    assert_nothing_hidden(&reply.text());
    assert_nothing_hidden(&listed.text());
    assert_nothing_hidden(&logs.text());
    assert_nothing_hidden(&format!("{saved:?}"));
}

#[rstest]
#[case::no_field(json!({}), "code is required")]
#[case::null(json!({"code": null}), "code is required")]
#[case::empty(json!({"code": ""}), "code is required")]
#[case::spaces(json!({"code": "   "}), "code is required")]
#[case::path(json!({"code": "../../user"}), "code is not a GitHub manifest code")]
#[case::inner_space(json!({"code": "ab cd"}), "code is not a GitHub manifest code")]
#[case::query(json!({"code": "abc?x=1"}), "code is not a GitHub manifest code")]
#[case::encoded(json!({"code": "abc%2Fdef"}), "code is not a GitHub manifest code")]
#[tokio::test]
async fn a_code_that_is_missing_or_not_one_never_reaches_github(
    #[case] body: Value,
    #[case] message: &str,
) {
    let app = with_key();
    app.github.lock().conversion = Some(Ok(conversion(None)));
    let reply = connect(&app, body).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error(), message);
    assert!(app.github.lock().codes.is_empty());
    assert!(app.github_apps.lock().is_empty());
}

#[tokio::test]
async fn a_body_that_is_not_json_is_a_bad_request() {
    let app = with_key();
    let reply = app
        .request(
            Method::POST,
            "/api/v1/github/apps",
            Some(BEARER),
            Some("{not json"),
        )
        .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert!(app.github.lock().codes.is_empty());
}

#[rstest]
#[case::refused(
    GitHubFailure::CodeRefused,
    StatusCode::BAD_REQUEST,
    "GitHub did not accept this code"
)]
#[case::server_error(
    GitHubFailure::Status(500),
    StatusCode::BAD_GATEWAY,
    "GitHub request failed: GitHub answered 500 to fake call"
)]
#[case::forbidden(
    GitHubFailure::Status(403),
    StatusCode::BAD_GATEWAY,
    "GitHub request failed: GitHub answered 403 to fake call"
)]
#[case::unexpected_ok(
    GitHubFailure::Status(200),
    StatusCode::BAD_GATEWAY,
    "GitHub request failed: GitHub answered 200 to fake call"
)]
#[tokio::test]
async fn a_failed_exchange_stores_nothing(
    #[case] failure: GitHubFailure,
    #[case] status: StatusCode,
    #[case] message: &str,
) {
    let logs = Logs::default();
    let _guard = logs.capture();
    let app = with_key();
    app.github.lock().conversion = Some(Err(failure));

    let reply = connect(&app, json!({"code": CODE})).await;

    assert_eq!(reply.status, status);
    assert_eq!(reply.error(), message);
    assert!(app.github_apps.lock().is_empty());
    assert!(!logs.text().contains(CODE), "{}", logs.text());
}

#[tokio::test]
async fn without_an_encryption_key_no_app_is_created() {
    let app = TestApp::new();
    app.github.lock().conversion = Some(Ok(conversion(None)));
    let reply = connect(&app, json!({"code": CODE})).await;
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(reply.error(), "encryption key not configured");
    assert!(app.github.lock().codes.is_empty());
    assert!(app.github_apps.lock().is_empty());
}

#[tokio::test]
async fn the_same_github_app_is_not_stored_twice() {
    let app = with_key();
    app.github.lock().conversion = Some(Ok(conversion(None)));
    assert_eq!(
        connect(&app, json!({"code": CODE})).await.status,
        StatusCode::CREATED
    );
    let again = connect(&app, json!({"code": "another-code"})).await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    assert_eq!(again.error(), "GitHub App already stored");
    assert_eq!(app.github_apps.lock().len(), 1);
}

#[tokio::test]
async fn apps_are_listed_in_the_order_of_the_store_without_their_secrets() {
    let app = TestApp::new();
    *app.github_apps.lock() = vec![
        stored("old", 2, "Iv23liOld", PEM),
        stored("new", 1, CLIENT_ID, PEM),
    ];
    let reply = get(&app, "/api/v1/github/apps").await;
    assert_eq!(reply.status, StatusCode::OK);
    let listed = reply.json();
    let ids: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["old", "new"]);
    assert_eq!(listed[0]["owner"], "owner-old");
    assert_eq!(
        listed[0]["install_url"],
        "https://github.com/apps/forgebox-old/installations/new"
    );
    let text = reply.text();
    assert_nothing_hidden(&text);
    assert!(!text.contains("Iv23liOld"));
    assert!(!text.contains("sealed"));
}

#[tokio::test]
async fn an_app_is_forgotten_once() {
    let app = TestApp::new();
    *app.github_apps.lock() = vec![stored("g1", 1, CLIENT_ID, PEM)];

    let deleted = call(&app, Method::DELETE, "/api/v1/github/apps/g1", None).await;
    assert_eq!(deleted.status, StatusCode::OK);
    assert_eq!(deleted.json(), json!({"status": "deleted"}));
    assert!(app.github_apps.lock().is_empty());

    let again = call(&app, Method::DELETE, "/api/v1/github/apps/g1", None).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
    assert_eq!(again.error(), "GitHub App not found");
}

#[tokio::test]
async fn no_app_means_no_repository_even_without_a_key() {
    let app = TestApp::new();
    let reply = get(&app, "/api/v1/github/repositories").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json(), json!([]));
    assert!(app.github.lock().keys.is_empty());
}

#[tokio::test]
async fn repositories_of_every_app_are_listed_by_name_once() {
    let logs = Logs::default();
    let _guard = logs.capture();
    let app = with_key();
    let other_pem = "-----BEGIN RSA PRIVATE KEY-----\nother-pem\n-----END RSA PRIVATE KEY-----\n";
    *app.github_apps.lock() = vec![
        stored("one", 2, CLIENT_ID, PEM),
        stored("two", 1, "Iv23liOther", other_pem),
    ];
    {
        let mut github = app.github.lock();
        github.repositories.insert(
            CLIENT_ID.to_owned(),
            Ok(vec![
                repository("acme/shop", true),
                repository("acme/api", false),
            ]),
        );
        github.repositories.insert(
            "Iv23liOther".to_owned(),
            Ok(vec![
                repository("ana/notes", true),
                repository("acme/shop", true),
            ]),
        );
    }

    let reply = get(&app, "/api/v1/github/repositories").await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(
        reply.json(),
        json!([
            {"name": "acme/api", "repository": "https://github.com/acme/api.git", "private": false},
            {"name": "acme/shop", "repository": "https://github.com/acme/shop.git", "private": true},
            {"name": "ana/notes", "repository": "https://github.com/ana/notes.git", "private": true}
        ])
    );
    assert_eq!(
        app.github.lock().keys,
        [
            (CLIENT_ID.to_owned(), PEM.to_owned()),
            ("Iv23liOther".to_owned(), other_pem.to_owned())
        ]
    );
    assert_nothing_hidden(&reply.text());
    assert_nothing_hidden(&logs.text());
    assert!(!logs.text().contains("other-pem"));
}

#[rstest]
#[case::unauthorized(GitHubFailure::Status(401), "GitHub answered 401 to fake call")]
#[case::server_error(GitHubFailure::Status(500), "GitHub answered 500 to fake call")]
#[case::bad_key(
    GitHubFailure::Key,
    "the app's private key is not an RSA key in PEM: no items found"
)]
#[tokio::test]
async fn one_app_github_refuses_fails_the_whole_list(
    #[case] failure: GitHubFailure,
    #[case] reason: &str,
) {
    let logs = Logs::default();
    let _guard = logs.capture();
    let app = with_key();
    *app.github_apps.lock() = vec![
        stored("one", 2, CLIENT_ID, PEM),
        stored("two", 1, "Iv23liOther", PEM),
    ];
    {
        let mut github = app.github.lock();
        github.repositories.insert(
            CLIENT_ID.to_owned(),
            Ok(vec![repository("acme/shop", true)]),
        );
        github
            .repositories
            .insert("Iv23liOther".to_owned(), Err(failure));
    }

    let reply = get(&app, "/api/v1/github/repositories").await;

    assert_eq!(reply.status, StatusCode::BAD_GATEWAY);
    assert_eq!(
        reply.error(),
        format!("GitHub request failed for ForgeBox-two: {reason}")
    );
    assert_nothing_hidden(&reply.text());
    assert_nothing_hidden(&logs.text());
    assert!(logs.text().contains("ForgeBox-two"), "{}", logs.text());
}

#[tokio::test]
async fn repositories_need_the_encryption_key_once_an_app_is_stored() {
    let app = TestApp::new();
    *app.github_apps.lock() = vec![stored("one", 1, CLIENT_ID, PEM)];
    let reply = get(&app, "/api/v1/github/repositories").await;
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(reply.error(), "encryption key not configured");
    assert!(app.github.lock().keys.is_empty());
}

#[tokio::test]
async fn secrets_sealed_with_another_key_are_not_sent_to_github() {
    let logs = Logs::default();
    let _guard = logs.capture();
    let app = TestApp::with(Options {
        secret_box: Some(Arc::new(fb_crypto::SecretBox::new(&[9u8; 32]).unwrap())),
        ..Options::default()
    });
    *app.github_apps.lock() = vec![stored("one", 1, CLIENT_ID, PEM)];

    let reply = get(&app, "/api/v1/github/repositories").await;

    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        reply.error(),
        "failed to open the secrets of GitHub App ForgeBox-one: decrypt: message authentication failed"
    );
    assert!(app.github.lock().keys.is_empty());
    assert_nothing_hidden(&logs.text());
}

#[rstest]
#[case(Method::GET, "/api/v1/github/apps", None, "failed to list GitHub Apps")]
#[case(
    Method::POST,
    "/api/v1/github/apps",
    Some(json!({"code": CODE})),
    "failed to store GitHub App"
)]
#[case(
    Method::DELETE,
    "/api/v1/github/apps/g1",
    None,
    "failed to delete GitHub App"
)]
#[case(
    Method::GET,
    "/api/v1/github/repositories",
    None,
    "failed to list GitHub Apps"
)]
#[tokio::test]
async fn a_store_failure_is_a_500(
    #[case] method: Method,
    #[case] path: &str,
    #[case] body: Option<Value>,
    #[case] message: &str,
) {
    let logs = Logs::default();
    let _guard = logs.capture();
    let app = with_key();
    app.github.lock().conversion = Some(Ok(conversion(Some(WEBHOOK_SECRET))));
    app.github_apps.fail.store(true, Ordering::SeqCst);

    let reply = call(&app, method, path, body).await;

    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        reply.error(),
        format!("{message}: fake GitHub App store: database is down")
    );
    assert_nothing_hidden(&reply.text());
    assert_nothing_hidden(&logs.text());
}
