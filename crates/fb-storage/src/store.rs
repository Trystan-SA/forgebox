//! The PostgreSQL store: connection pool, plugin identity, migrations.
//!
//! One pool backs every responsibility (specs 2.2.3). The store holds no
//! other state, so any number of processes can use the same database
//! (specs 14.2.1).

use std::time::Duration;

use async_trait::async_trait;
use fb_sdk::Plugin;
use serde_json::{Map, Value};
use sqlx::{PgPool, postgres::PgPoolOptions};

use crate::error::{Error, Result};
use crate::migrate;

/// Upper bound of pooled connections. The Go pool was bounded the same way so
/// a burst of requests cannot open unlimited connections.
pub const MAX_CONNECTIONS: u32 = 25;
/// Connections kept open when idle.
pub const MIN_CONNECTIONS: u32 = 5;
/// Age after which a pooled connection is recycled.
pub const MAX_CONNECTION_LIFETIME: Duration = Duration::from_secs(30 * 60);

/// PostgreSQL storage for ForgeBox.
///
/// Implements every store trait of `fb-sdk` (`TaskStore`, `SessionStore`,
/// `AuditStore`, `UserStore`, `AutomationStore`, `AppStore`, `ProviderStore`,
/// `AgentStore`, hence `StoragePlugin`) and `BrainStore`.
#[derive(Debug, Clone)]
pub struct PgStore {
    pub(crate) pool: PgPool,
}

impl PgStore {
    /// Opens the pool for `dsn`, checks the connection and runs the
    /// migrations.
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

    /// Wraps an existing pool. Does not migrate; call [`PgStore::migrate`].
    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Applies the idempotent migrations (see [`crate::MIGRATIONS`]).
    pub async fn migrate(&self) -> Result<()> {
        migrate::run(&self.pool).await
    }

    /// The underlying pool.
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Closes the pool once in-flight queries finish.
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

    /// No-op; configuration is handled in [`PgStore::connect`].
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
    fn store_is_a_storage_plugin_and_brain_store() {
        fn assert_storage<T: fb_sdk::StoragePlugin + fb_sdk::BrainStore>() {}
        assert_storage::<PgStore>();
    }
}
