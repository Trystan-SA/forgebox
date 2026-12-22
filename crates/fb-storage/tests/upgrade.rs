#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use fb_storage::{PgStore, UnitJournal};
use sqlx::{AssertSqlSafe, Connection, PgConnection};
use uuid::Uuid;

#[tokio::test]
async fn an_attachment_table_made_without_its_order_column_is_completed() {
    let dsn = std::env::var("FORGEBOX_TEST_DATABASE_URL")
        .expect("FORGEBOX_TEST_DATABASE_URL must point at a PostgreSQL with pgvector");
    let name = format!("upgrade_{}", Uuid::new_v4().simple());
    let mut admin = PgConnection::connect(&dsn).await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!("CREATE DATABASE {name}")))
        .execute(&mut admin)
        .await
        .unwrap();
    let (server, _) = dsn.rsplit_once('/').unwrap();
    let old = format!("{server}/{name}");

    drop(PgStore::connect(&old).await.unwrap());
    let mut conn = PgConnection::connect(&old).await.unwrap();
    sqlx::raw_sql("ALTER TABLE unit_attachments DROP COLUMN seq")
        .execute(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();

    let upgraded = PgStore::connect(&old).await.unwrap();
    let listed = upgraded.list_attachments("unit").await;

    drop(upgraded);
    sqlx::raw_sql(AssertSqlSafe(format!("DROP DATABASE {name} WITH (FORCE)")))
        .execute(&mut admin)
        .await
        .unwrap();
    assert_eq!(listed.unwrap(), []);
}
