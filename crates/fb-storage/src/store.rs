use std::time::Duration;

use async_trait::async_trait;
use fb_sdk::Plugin;
use serde_json::{Map, Value};
use sqlx::{PgPool, postgres::PgPoolOptions};

use crate::error::{Error, Result};
use crate::migrate;

pub const MAX_CONNECTIONS: u32 = 25;
pub const MIN_CONNECTIONS: u32 = 5;
pub const MAX_CONNECTION_LIFETIME: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone)]
pub struct PgStore {
    pub(crate) pool: PgPool,
}

impl PgStore {
    pub async fn connect(dsn: &str) -> Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(MAX_CONNECTIONS)
            .min_connections(MIN_CONNECTIONS)
            .max_lifetime(MAX_CONNECTION_LIFETIME)
            .connect(dsn)
            .await
            .map_err(Error::Connect)?;
        let store = Self::from_pool(pool);
        store.migrate().await?;
        tracing::info!(driver = "postgres", "storage connected");
        Ok(store)
    }

    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn migrate(&self) -> Result<()> {
        migrate::run(&self.pool).await
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }
}

#[async_trait]
impl Plugin for PgStore {
    fn name(&self) -> &str {
        "postgres"
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    async fn init(&self, _config: Map<String, Value>) -> fb_sdk::Result<()> {
        Ok(())
    }

    async fn shutdown(&self) -> fb_sdk::Result<()> {
        self.close().await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lazy_store() -> PgStore {
        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://u:p@127.0.0.1:1/db")
            .unwrap();
        PgStore::from_pool(pool)
    }

    #[tokio::test]
    async fn plugin_identity_matches_go() {
        let store = lazy_store();
        assert_eq!(store.name(), "postgres");
        assert_eq!(store.version(), "1.0.0");
        store.init(Map::new()).await.unwrap();
        store.shutdown().await.unwrap();
        assert!(store.pool().is_closed());
    }

    #[tokio::test]
    async fn invalid_dsn_is_reported() {
        let err = PgStore::connect("not a dsn").await.unwrap_err();
        assert!(matches!(err, Error::Connect(_)), "{err}");
    }

    #[test]
    fn store_is_a_storage_plugin() {
        fn assert_storage<T: fb_sdk::StoragePlugin>() {}
        assert_storage::<PgStore>();
    }
}
