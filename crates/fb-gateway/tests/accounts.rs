#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use chrono::{Duration, Utc};
use fb_auth::Role;
use fb_gateway::{Accounts, StoreAccounts};
use fb_sdk::{UserRecord, UserStore};
use fb_storage::PgStore;
use uuid::Uuid;

async fn store() -> Arc<PgStore> {
    let dsn = std::env::var("FORGEBOX_TEST_DATABASE_URL")
        .expect("FORGEBOX_TEST_DATABASE_URL must point at a PostgreSQL with pgvector");
    Arc::new(PgStore::connect(&dsn).await.expect("connect and migrate"))
}

async fn account(store: &PgStore, role: &str, disabled: bool) -> String {
    let id = Uuid::new_v4().to_string();
    store
        .create_user(&UserRecord {
            id: id.clone(),
            name: "Ana".into(),
            email: format!("{id}@example.com"),
            password_hash: "hash".into(),
            role: role.into(),
            disabled,
            ..UserRecord::default()
        })
        .await
        .unwrap();
    id
}

fn token() -> String {
    Uuid::new_v4().simple().to_string()
}

#[tokio::test]
async fn a_token_has_the_role_of_the_account_that_signed_in_with_it() {
    let s = store().await;
    let accounts = StoreAccounts::new(s.clone(), s.clone());
    for (role, expected) in [
        ("admin", Role::Admin),
        ("manager", Role::Manager),
        ("user", Role::User),
        ("viewer", Role::User),
    ] {
        let user_id = account(&s, role, false).await;
        let token = token();
        accounts.sign_in(&user_id, &token).await.unwrap();
        assert_eq!(
            accounts.role(&token).await.unwrap(),
            Some(expected),
            "{role}"
        );
    }
}

#[tokio::test]
async fn a_token_nobody_signed_in_with_has_no_role() {
    let s = store().await;
    let accounts = StoreAccounts::new(s.clone(), s.clone());
    assert_eq!(accounts.role(&token()).await.unwrap(), None);
}

#[tokio::test]
async fn a_disabled_account_has_no_role_even_with_a_live_sign_in() {
    let s = store().await;
    let accounts = StoreAccounts::new(s.clone(), s.clone());
    let user_id = account(&s, "admin", true).await;
    let token = token();
    accounts.sign_in(&user_id, &token).await.unwrap();
    assert_eq!(accounts.role(&token).await.unwrap(), None);
}

#[tokio::test]
async fn an_account_that_does_not_exist_has_no_role() {
    let s = store().await;
    let accounts = StoreAccounts::new(s.clone(), s.clone());
    let token = token();
    accounts.sign_in("never-created", &token).await.unwrap();
    assert_eq!(accounts.role(&token).await.unwrap(), None);
}

#[tokio::test]
async fn a_sign_in_stops_counting_at_its_expiry() {
    let s = store().await;
    let accounts = StoreAccounts::new(s.clone(), s.clone());
    let user_id = account(&s, "admin", false).await;
    let token = token();
    accounts.sign_in(&user_id, &token).await.unwrap();
    let in_29_days = Utc::now() + Duration::days(29);
    let in_31_days = Utc::now() + Duration::days(31);
    assert_eq!(
        accounts.role_at(&token, in_29_days).await.unwrap(),
        Some(Role::Admin)
    );
    assert_eq!(accounts.role_at(&token, in_31_days).await.unwrap(), None);
}
