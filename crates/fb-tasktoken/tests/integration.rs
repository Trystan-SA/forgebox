//! Tests against a live PostgreSQL (port of `internal/tasktoken/store_test.go`).
//!
//! Run with `FORGEBOX_TEST_DATABASE_URL=postgres://... cargo test -p
//! fb-tasktoken --features integration`.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use fb_storage::PgStore;
use fb_tasktoken::{Claims, PREFIX, TokenStore};
use uuid::Uuid;

async fn store() -> TokenStore {
    let dsn = std::env::var("FORGEBOX_TEST_DATABASE_URL")
        .expect("FORGEBOX_TEST_DATABASE_URL must point at a PostgreSQL with pgvector");
    let pg = PgStore::connect(&dsn).await.expect("connect and migrate");
    TokenStore::new(&pg)
}

fn id(prefix: &str) -> String {
    format!("{prefix}-{}", Uuid::new_v4())
}

#[tokio::test]
async fn issue_and_resolve_a_fresh_token() {
    let s = store().await;
    let (user, task) = (id("user"), id("task"));
    let token = s
        .issue(&user, &task, Duration::from_secs(60))
        .await
        .unwrap();
    assert!(token.starts_with(PREFIX));
    assert_eq!(
        s.resolve(&token).await.unwrap(),
        Some(Claims {
            user_id: user,
            task_id: task
        })
    );
}

#[tokio::test]
async fn expired_token_does_not_resolve() {
    let s = store().await;
    let token = s.issue("u", "t", Duration::from_nanos(1)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(s.resolve(&token).await.unwrap(), None);
}

#[tokio::test]
async fn revoked_token_does_not_resolve() {
    let s = store().await;
    let token = s.issue("u", "t", Duration::from_secs(60)).await.unwrap();
    s.revoke(&token).await.unwrap();
    assert_eq!(s.resolve(&token).await.unwrap(), None);
}

#[tokio::test]
async fn unknown_token_does_not_resolve() {
    let s = store().await;
    assert_eq!(s.resolve("fbtask_does-not-exist").await.unwrap(), None);
}

#[tokio::test]
async fn revoke_is_idempotent() {
    let s = store().await;
    s.revoke("fbtask_does-not-exist").await.unwrap();
    let token = s.issue("u", "t", Duration::from_secs(60)).await.unwrap();
    s.revoke(&token).await.unwrap();
    s.revoke(&token).await.unwrap();
}

/// 14.3.6: another replica is another store on another pool.
#[tokio::test]
async fn token_is_valid_and_revocable_across_stores() {
    let a = store().await;
    let b = store().await;
    let token = a.issue("u", "t", Duration::from_secs(60)).await.unwrap();
    assert!(b.resolve(&token).await.unwrap().is_some());
    b.revoke(&token).await.unwrap();
    assert_eq!(a.resolve(&token).await.unwrap(), None);
}

#[tokio::test]
async fn purge_expired_removes_only_expired_tokens() {
    let s = store().await;
    let live = s.issue("u", "t", Duration::from_secs(60)).await.unwrap();
    s.issue("u", "t", Duration::from_nanos(1)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(s.purge_expired().await.unwrap() >= 1);
    assert!(s.resolve(&live).await.unwrap().is_some());
}
