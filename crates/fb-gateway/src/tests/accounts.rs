use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::http::{Method, StatusCode};
use chrono::{Duration, Utc};
use fb_auth::Role;
use fb_sdk::UserRecord;
use fb_storage::SignIn;
use rstest::rstest;
use serde_json::{Value, json};

use super::fakes::{MANAGER_TOKEN, MemSignIns, MemStore, Options, TestApp};
use crate::ports::{Accounts, SIGN_IN_LIFETIME_DAYS, StoreAccounts};

const TOKEN: &str = "a-login-token";

fn user(id: &str, role: &str, disabled: bool) -> UserRecord {
    UserRecord {
        id: id.to_owned(),
        email: format!("{id}@x.io"),
        role: role.to_owned(),
        disabled,
        ..UserRecord::default()
    }
}

fn sign_in(token: &str, user_id: &str, expires_in: Duration) -> SignIn {
    let now = Utc::now();
    SignIn {
        token_hash: fb_auth::token_hash(token),
        user_id: user_id.to_owned(),
        created_at: now - Duration::days(1),
        expires_at: now + expires_in,
    }
}

fn accounts(users: Vec<UserRecord>, sign_ins: Vec<SignIn>) -> (StoreAccounts, Arc<MemSignIns>) {
    let store = Arc::new(MemStore::default());
    store.lock().users = users;
    let signs = Arc::new(MemSignIns::default());
    *signs.lock() = sign_ins;
    (StoreAccounts::new(signs.clone(), store), signs)
}

#[rstest]
#[case::admin("admin", Some(Role::Admin))]
#[case::manager("manager", Some(Role::Manager))]
#[case::user("user", Some(Role::User))]
#[case::viewer("viewer", Some(Role::User))]
#[case::unknown("owner", Some(Role::User))]
#[tokio::test]
async fn a_known_sign_in_has_the_role_of_its_account(
    #[case] role: &str,
    #[case] expected: Option<Role>,
) {
    let (accounts, _) = accounts(
        vec![user("u1", role, false)],
        vec![sign_in(TOKEN, "u1", Duration::days(5))],
    );
    assert_eq!(accounts.role(TOKEN).await.unwrap(), expected);
}

#[tokio::test]
async fn a_token_nobody_signed_in_with_has_no_role() {
    let (accounts, _) = accounts(vec![user("u1", "admin", false)], vec![]);
    assert_eq!(accounts.role(TOKEN).await.unwrap(), None);
}

#[tokio::test]
async fn an_expired_sign_in_has_no_role() {
    let (accounts, _) = accounts(
        vec![user("u1", "admin", false)],
        vec![sign_in(TOKEN, "u1", Duration::seconds(-1))],
    );
    assert_eq!(accounts.role(TOKEN).await.unwrap(), None);
}

#[tokio::test]
async fn a_sign_in_lasts_until_its_expiry_instant_excluded() {
    let (accounts, signs) = accounts(vec![user("u1", "admin", false)], vec![]);
    let record = sign_in(TOKEN, "u1", Duration::days(1));
    let expires_at = record.expires_at;
    *signs.lock() = vec![record];
    assert_eq!(
        accounts
            .role_at(TOKEN, expires_at - Duration::seconds(1))
            .await
            .unwrap(),
        Some(Role::Admin)
    );
    assert_eq!(accounts.role_at(TOKEN, expires_at).await.unwrap(), None);
}

#[rstest]
#[case::disabled(vec![user("u1", "admin", true)])]
#[case::deleted(vec![])]
#[tokio::test]
async fn a_sign_in_of_a_disabled_or_missing_account_has_no_role(#[case] users: Vec<UserRecord>) {
    let (accounts, _) = accounts(users, vec![sign_in(TOKEN, "u1", Duration::days(5))]);
    assert_eq!(accounts.role(TOKEN).await.unwrap(), None);
}

#[tokio::test]
async fn a_store_failure_is_an_error_not_a_missing_role() {
    let (accounts, signs) = accounts(vec![user("u1", "admin", false)], vec![]);
    signs.fail.store(true, Ordering::SeqCst);
    assert!(accounts.role(TOKEN).await.is_err());
}

#[tokio::test]
async fn signing_in_stores_the_hash_of_the_token_for_thirty_days() {
    let (accounts, signs) = accounts(vec![user("u1", "manager", false)], vec![]);

    accounts.sign_in("u1", TOKEN).await.unwrap();

    let stored = signs.lock().clone();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].user_id, "u1");
    assert_eq!(stored[0].token_hash, fb_auth::token_hash(TOKEN));
    assert!(!format!("{:?}", stored[0]).contains(TOKEN));
    assert_eq!(
        stored[0].expires_at - stored[0].created_at,
        Duration::days(SIGN_IN_LIFETIME_DAYS)
    );
    assert_eq!(accounts.role(TOKEN).await.unwrap(), Some(Role::Manager));
}

const MANAGEMENT: [(Method, &str, Option<&str>); 11] = [
    (
        Method::POST,
        "/api/v1/projects",
        Some(r#"{"repository":"git@example.com:acme/x.git"}"#),
    ),
    (Method::GET, "/api/v1/github/apps", None),
    (
        Method::POST,
        "/api/v1/github/apps",
        Some(r#"{"code":"abc"}"#),
    ),
    (Method::DELETE, "/api/v1/github/apps/g1", None),
    (Method::GET, "/api/v1/github/repositories", None),
    (Method::GET, "/api/v1/github/shared", None),
    (Method::POST, "/api/v1/github/device", None),
    (
        Method::POST,
        "/api/v1/github/device/poll",
        Some(r#"{"handle":"x"}"#),
    ),
    (Method::GET, "/api/v1/github/connections", None),
    (Method::DELETE, "/api/v1/github/connections/c1", None),
    (Method::DELETE, "/api/v1/projects/p1", None),
];

async fn call(
    app: &TestApp,
    route: &(Method, &str, Option<&str>),
    auth: Option<&str>,
) -> (StatusCode, Value) {
    let reply = app.request(route.0.clone(), route.1, auth, route.2).await;
    let body = serde_json::from_slice(&reply.body).unwrap_or(Value::Null);
    (reply.status, body)
}

#[tokio::test]
async fn no_token_is_asked_to_sign_in() {
    let app = TestApp::new();
    for route in &MANAGEMENT {
        let (status, body) = call(&app, route, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{} {}", route.0, route.1);
        assert_eq!(body, json!({"error": "sign in again"}));
    }
}

#[tokio::test]
async fn a_token_without_sign_in_is_asked_to_sign_in_again() {
    let app = TestApp::new();
    for route in &MANAGEMENT {
        let (status, body) = call(&app, route, Some("Bearer never-signed-in")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{} {}", route.0, route.1);
        assert_eq!(body, json!({"error": "sign in again"}));
    }
}

#[tokio::test]
async fn a_user_may_not_manage() {
    let app = TestApp::new();
    app.accounts.allow("plain", Role::User);
    for route in &MANAGEMENT {
        let (status, body) = call(&app, route, Some("Bearer plain")).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{} {}", route.0, route.1);
        assert_eq!(
            body,
            json!({"error": "only an administrator or a manager can do this"})
        );
    }
    assert!(app.work.lock().projects.is_empty());
    assert!(app.github_apps.lock().is_empty());
    assert!(app.github_connections.lock().is_empty());
}

#[tokio::test]
async fn a_task_token_may_not_manage() {
    let app = TestApp::new();
    for route in &MANAGEMENT {
        let (status, _) = call(&app, route, Some("Bearer fbtask_x")).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{} {}", route.0, route.1);
    }
}

#[rstest]
#[case::admin(Role::Admin)]
#[case::manager(Role::Manager)]
#[tokio::test]
async fn an_administrator_or_a_manager_goes_through(#[case] role: Role) {
    let app = TestApp::new();
    app.accounts.allow("boss", role);
    for route in &MANAGEMENT {
        let (status, _) = call(&app, route, Some("Bearer boss")).await;
        assert_ne!(status, StatusCode::UNAUTHORIZED, "{} {}", route.0, route.1);
        assert_ne!(status, StatusCode::FORBIDDEN, "{} {}", route.0, route.1);
    }
}

#[tokio::test]
async fn listing_projects_stays_open_to_every_signed_in_caller() {
    let app = TestApp::new();
    app.accounts.allow("plain", Role::User);
    let reply = app
        .request(Method::GET, "/api/v1/projects", Some("Bearer plain"), None)
        .await;
    assert_eq!(reply.status, StatusCode::OK);
}

#[tokio::test]
async fn a_failing_account_check_is_a_500() {
    let app = TestApp::new();
    app.accounts.fail.store(true, Ordering::SeqCst);
    let reply = app
        .request(
            Method::GET,
            "/api/v1/github/connections",
            Some(&format!("Bearer {MANAGER_TOKEN}")),
            None,
        )
        .await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        reply.error(),
        "failed to check the caller: database is down"
    );
}

#[tokio::test]
async fn logging_in_records_the_sign_in_of_the_token_it_returns() {
    let app = TestApp::new();
    let record = UserRecord {
        password_hash: fb_auth::hash_password("right").unwrap(),
        ..user("u1", "manager", false)
    };
    app.store.lock().users.push(record);

    let ok = app
        .post(
            "/api/v1/auth/login",
            r#"{"email":"u1@x.io","password":"right"}"#,
        )
        .await;

    assert_eq!(ok.status, StatusCode::OK, "{}", ok.text());
    let token = ok.json()["token"].as_str().unwrap().to_owned();
    assert_eq!(
        *app.accounts.signed_in.lock().unwrap(),
        vec![("u1".to_owned(), token)]
    );
}

#[tokio::test]
async fn a_login_whose_sign_in_cannot_be_recorded_gives_no_token() {
    let app = TestApp::new();
    let record = UserRecord {
        password_hash: fb_auth::hash_password("right").unwrap(),
        ..user("u1", "manager", false)
    };
    app.store.lock().users.push(record);
    app.accounts.fail.store(true, Ordering::SeqCst);

    let reply = app
        .post(
            "/api/v1/auth/login",
            r#"{"email":"u1@x.io","password":"right"}"#,
        )
        .await;

    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(reply.error(), "failed to log in: database is down");
    assert!(!reply.text().contains("token"));
}

fn app_with_store_accounts(users: Vec<UserRecord>, sign_ins: Vec<SignIn>) -> TestApp {
    let (accounts, _) = accounts(users, sign_ins);
    TestApp::with(Options {
        accounts: Some(Arc::new(accounts)),
        ..Options::default()
    })
}

#[rstest]
#[case::expired(vec![user("u1", "admin", false)], Duration::seconds(-1))]
#[case::disabled(vec![user("u1", "admin", true)], Duration::days(5))]
#[case::deleted(vec![], Duration::days(5))]
#[tokio::test]
async fn a_sign_in_that_no_longer_counts_is_asked_to_sign_in_again_on_every_route(
    #[case] users: Vec<UserRecord>,
    #[case] expires_in: Duration,
) {
    let app = app_with_store_accounts(users, vec![sign_in(TOKEN, "u1", expires_in)]);
    for route in &MANAGEMENT {
        let (status, body) = call(&app, route, Some(&format!("Bearer {TOKEN}"))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{} {}", route.0, route.1);
        assert_eq!(body, json!({"error": "sign in again"}));
    }
}

#[rstest]
#[case::admin("admin", true)]
#[case::manager("manager", true)]
#[case::user("user", false)]
#[case::viewer("viewer", false)]
#[tokio::test]
async fn a_live_sign_in_manages_only_with_the_role_of_its_account(
    #[case] role: &str,
    #[case] manages: bool,
) {
    let app = app_with_store_accounts(
        vec![user("u1", role, false)],
        vec![sign_in(TOKEN, "u1", Duration::days(5))],
    );
    for route in &MANAGEMENT {
        let (status, _) = call(&app, route, Some(&format!("Bearer {TOKEN}"))).await;
        assert_eq!(
            status != StatusCode::FORBIDDEN,
            manages,
            "{} {}",
            route.0,
            route.1
        );
        assert_ne!(status, StatusCode::UNAUTHORIZED, "{} {}", route.0, route.1);
    }
}
