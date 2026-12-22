#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use fb_storage::{ClaudeTokenStore, PgStore};
use uuid::Uuid;

#[tokio::test]
async fn a_person_has_one_token_until_they_disconnect() {
    let dsn = std::env::var("FORGEBOX_TEST_DATABASE_URL")
        .expect("FORGEBOX_TEST_DATABASE_URL must point at a PostgreSQL with pgvector");
    let store = PgStore::connect(&dsn).await.expect("connect and migrate");
    let user = format!("user-{}", Uuid::new_v4());

    assert_eq!(store.claude_token(&user).await.unwrap(), None);
    store.save_claude_token(&user, "first").await.unwrap();
    store.save_claude_token(&user, "second").await.unwrap();
    assert_eq!(
        store.claude_token(&user).await.unwrap().as_deref(),
        Some("second")
    );
    assert!(store.delete_claude_token(&user).await.unwrap());
    assert!(!store.delete_claude_token(&user).await.unwrap());
    assert_eq!(store.claude_token(&user).await.unwrap(), None);
}
