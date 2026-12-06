#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{DateTime, Duration, SubsecRound, Utc};
use fb_storage::{PgStore, SignIn, SignInStore};
use uuid::Uuid;

async fn store() -> PgStore {
    let dsn = std::env::var("FORGEBOX_TEST_DATABASE_URL")
        .expect("FORGEBOX_TEST_DATABASE_URL must point at a PostgreSQL with pgvector");
    PgStore::connect(&dsn).await.expect("connect and migrate")
}

fn now() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(6)
}

fn sign_in(created_at: DateTime<Utc>, lifetime: Duration) -> SignIn {
    SignIn {
        token_hash: Uuid::new_v4().simple().to_string(),
        user_id: "user-1".into(),
        created_at,
        expires_at: created_at + lifetime,
    }
}

#[tokio::test]
async fn a_sign_in_is_stored_and_found_by_the_hash_of_its_token() {
    let s = store().await;
    let stored = sign_in(now(), Duration::days(30));
    s.create_sign_in(&stored).await.unwrap();

    assert_eq!(
        s.find_sign_in(&stored.token_hash).await.unwrap(),
        Some(stored)
    );
}

#[tokio::test]
async fn an_unknown_hash_finds_nothing() {
    let s = store().await;
    assert_eq!(s.find_sign_in("never-stored").await.unwrap(), None);
}

#[tokio::test]
async fn signing_in_forgets_the_sign_ins_that_expired_before_it() {
    let s = store().await;
    let old = sign_in(now() - Duration::days(40), Duration::days(30));
    let current = sign_in(now() - Duration::days(1), Duration::days(30));
    s.create_sign_in(&old).await.unwrap();
    s.create_sign_in(&current).await.unwrap();
    let fresh = sign_in(now(), Duration::days(30));

    s.create_sign_in(&fresh).await.unwrap();

    assert_eq!(s.find_sign_in(&old.token_hash).await.unwrap(), None);
    assert_eq!(
        s.find_sign_in(&current.token_hash).await.unwrap(),
        Some(current)
    );
    assert_eq!(
        s.find_sign_in(&fresh.token_hash).await.unwrap(),
        Some(fresh)
    );
}

#[tokio::test]
async fn the_same_token_signed_in_twice_keeps_the_first_record() {
    let s = store().await;
    let first = sign_in(now(), Duration::days(30));
    s.create_sign_in(&first).await.unwrap();
    let again = SignIn {
        user_id: "someone-else".into(),
        ..first.clone()
    };

    s.create_sign_in(&again).await.unwrap();

    assert_eq!(
        s.find_sign_in(&first.token_hash).await.unwrap(),
        Some(first)
    );
}
