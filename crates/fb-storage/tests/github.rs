#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{DateTime, Duration, SubsecRound, Utc};
use fb_storage::{
    Addition, GitHubApp, GitHubAppStore, GitHubConnection, GitHubConnectionStore, PgStore,
};
use uuid::Uuid;

async fn store() -> PgStore {
    let dsn = std::env::var("FORGEBOX_TEST_DATABASE_URL")
        .expect("FORGEBOX_TEST_DATABASE_URL must point at a PostgreSQL with pgvector");
    PgStore::connect(&dsn).await.expect("connect and migrate")
}

fn now() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(6)
}

fn app_id() -> i64 {
    i64::from(Uuid::new_v4().as_fields().0) + 1
}

fn app(secret_box: &fb_crypto::SecretBox, created_at: DateTime<Utc>) -> GitHubApp {
    let id = Uuid::new_v4().to_string();
    GitHubApp {
        app_id: app_id(),
        slug: format!("forgebox-{id}"),
        name: format!("ForgeBox-{id}"),
        owner: "acme".into(),
        client_id: format!("Iv23li{id}"),
        html_url: format!("https://github.com/apps/forgebox-{id}"),
        pem_sealed: secret_box.encrypt(b"pem of the app").unwrap(),
        client_secret_sealed: secret_box.encrypt(b"client secret").unwrap(),
        webhook_secret_sealed: String::new(),
        id,
        created_by: "ana".into(),
        created_at,
    }
}

#[tokio::test]
async fn an_app_is_stored_with_its_sealed_secrets_and_listed_oldest_first() {
    let s = store().await;
    let secret_box = fb_crypto::SecretBox::new(&[7u8; 32]).unwrap();
    let older = app(&secret_box, now() - Duration::hours(2));
    let newer = GitHubApp {
        webhook_secret_sealed: secret_box.encrypt(b"hook secret").unwrap(),
        ..app(&secret_box, now() - Duration::hours(1))
    };
    assert_eq!(s.create_github_app(&newer).await.unwrap(), Addition::Added);
    assert_eq!(s.create_github_app(&older).await.unwrap(), Addition::Added);

    let listed: Vec<GitHubApp> = s
        .list_github_apps()
        .await
        .unwrap()
        .into_iter()
        .filter(|a| a.id == older.id || a.id == newer.id)
        .collect();

    assert_eq!(listed, vec![older.clone(), newer.clone()]);
    assert_eq!(
        secret_box.decrypt(&listed[0].pem_sealed).unwrap(),
        b"pem of the app"
    );
    assert_eq!(
        secret_box
            .decrypt(&listed[1].webhook_secret_sealed)
            .unwrap(),
        b"hook secret"
    );
    assert_eq!(listed[0].webhook_secret_sealed, "");

    assert!(s.delete_github_app(&older.id).await.unwrap());
    assert!(s.delete_github_app(&newer.id).await.unwrap());
}

#[tokio::test]
async fn the_same_github_app_is_stored_once() {
    let s = store().await;
    let secret_box = fb_crypto::SecretBox::new(&[7u8; 32]).unwrap();
    let first = app(&secret_box, now());
    let again = GitHubApp {
        app_id: first.app_id,
        ..app(&secret_box, now())
    };
    assert_eq!(s.create_github_app(&first).await.unwrap(), Addition::Added);
    assert_eq!(
        s.create_github_app(&again).await.unwrap(),
        Addition::Duplicate
    );
    let ids: Vec<String> = s
        .list_github_apps()
        .await
        .unwrap()
        .into_iter()
        .filter(|a| a.app_id == first.app_id)
        .map(|a| a.id)
        .collect();
    assert_eq!(ids, vec![first.id.clone()]);
    assert!(s.delete_github_app(&first.id).await.unwrap());
}

#[tokio::test]
async fn deleting_forgets_the_app_once() {
    let s = store().await;
    let secret_box = fb_crypto::SecretBox::new(&[7u8; 32]).unwrap();
    let stored = app(&secret_box, now());
    s.create_github_app(&stored).await.unwrap();

    assert!(s.delete_github_app(&stored.id).await.unwrap());
    assert!(!s.delete_github_app(&stored.id).await.unwrap());
    assert!(!s.delete_github_app("never-stored").await.unwrap());
    assert!(
        s.list_github_apps()
            .await
            .unwrap()
            .iter()
            .all(|a| a.id != stored.id)
    );
}

fn connection(
    secret_box: &fb_crypto::SecretBox,
    github_id: i64,
    created_at: DateTime<Utc>,
) -> GitHubConnection {
    GitHubConnection {
        id: Uuid::new_v4().to_string(),
        github_id,
        login: "ana".into(),
        token_sealed: secret_box.encrypt(b"ghu_first").unwrap(),
        created_by: "ana".into(),
        created_at,
    }
}

#[tokio::test]
async fn a_connection_is_stored_sealed_and_listed_oldest_first() {
    let s = store().await;
    let secret_box = fb_crypto::SecretBox::new(&[7u8; 32]).unwrap();
    let older = connection(&secret_box, app_id(), now() - Duration::hours(2));
    let newer = connection(&secret_box, app_id(), now() - Duration::hours(1));
    s.save_github_connection(&newer).await.unwrap();
    s.save_github_connection(&older).await.unwrap();

    let listed: Vec<GitHubConnection> = s
        .list_github_connections()
        .await
        .unwrap()
        .into_iter()
        .filter(|c| c.id == older.id || c.id == newer.id)
        .collect();

    assert_eq!(listed, vec![older.clone(), newer.clone()]);
    assert_eq!(
        secret_box.decrypt(&listed[0].token_sealed).unwrap(),
        b"ghu_first"
    );
    assert!(s.delete_github_connection(&older.id).await.unwrap());
    assert!(s.delete_github_connection(&newer.id).await.unwrap());
}

#[tokio::test]
async fn connecting_the_same_account_again_replaces_its_token_and_keeps_its_record() {
    let s = store().await;
    let secret_box = fb_crypto::SecretBox::new(&[7u8; 32]).unwrap();
    let first = connection(&secret_box, app_id(), now() - Duration::hours(1));
    s.save_github_connection(&first).await.unwrap();
    let again = GitHubConnection {
        id: Uuid::new_v4().to_string(),
        login: "ana-renamed".into(),
        token_sealed: secret_box.encrypt(b"ghu_second").unwrap(),
        created_at: now(),
        ..first.clone()
    };
    s.save_github_connection(&again).await.unwrap();

    let stored: Vec<GitHubConnection> = s
        .list_github_connections()
        .await
        .unwrap()
        .into_iter()
        .filter(|c| c.github_id == first.github_id)
        .collect();

    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].id, first.id);
    assert_eq!(stored[0].created_at, first.created_at);
    assert_eq!(stored[0].login, "ana-renamed");
    assert_eq!(
        secret_box.decrypt(&stored[0].token_sealed).unwrap(),
        b"ghu_second"
    );
    assert!(s.delete_github_connection(&first.id).await.unwrap());
}

#[tokio::test]
async fn deleting_forgets_the_connection_once() {
    let s = store().await;
    let secret_box = fb_crypto::SecretBox::new(&[7u8; 32]).unwrap();
    let stored = connection(&secret_box, app_id(), now());
    s.save_github_connection(&stored).await.unwrap();

    assert!(s.delete_github_connection(&stored.id).await.unwrap());
    assert!(!s.delete_github_connection(&stored.id).await.unwrap());
    assert!(!s.delete_github_connection("never-stored").await.unwrap());
}
