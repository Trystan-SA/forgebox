//! Short-lived opaque tokens bound to a `(user_id, task_id)` pair: the Rust
//! port of `internal/tasktoken` (specs 7.4.3.2).
//!
//! The engine issues a token per task and the in-VM tools present it to the
//! gateway's own API. Unlike the Go store, tokens live in PostgreSQL (table
//! `task_tokens`, created by `fb-storage`), so a token issued by one replica
//! is accepted, and revoked, on every replica (specs 14.3.6, 7.2.5).
//!
//! Only the SHA-256 of a token is stored. A leaked database therefore does not
//! leak usable tokens. Expiry is judged by the database clock so replicas with
//! skewed clocks agree.
//!
//! Expired rows no longer resolve but stay until [`TokenStore::purge_expired`]
//! (idempotent, safe to run on every replica at once, specs 14.2.6) or
//! [`TokenStore::revoke`] removes them.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use fb_storage::PgStore;
use sha2::{Digest, Sha256};
use sqlx::PgPool;

/// Opaque-token prefix that distinguishes a ForgeBox task token from other
/// bearer tokens accepted by the gateway.
pub const PREFIX: &str = "fbtask_";

/// Random bytes in a token (before base64).
const RAW_LEN: usize = 32;

/// Result alias of this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Task-token failures.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The operating system could not provide random bytes.
    #[error("tasktoken: random bytes: {0}")]
    Random(#[from] getrandom::Error),

    /// The time to live cannot be represented by the database.
    #[error("tasktoken: ttl {0:?} out of range")]
    TtlOutOfRange(Duration),

    /// A query failed.
    #[error("tasktoken: {context}: {source}")]
    Query {
        /// What was being attempted, e.g. `issue`.
        context: &'static str,
        /// Driver error.
        #[source]
        source: sqlx::Error,
    },
}

/// The identity a token is bound to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claims {
    /// Owner of the task.
    pub user_id: String,
    /// The task the token was issued for.
    pub task_id: String,
}

/// Largest ttl accepted, so `now() + ttl` cannot overflow PostgreSQL's
/// timestamp range (about 290 000 years of headroom is far more than needed).
const MAX_TTL: Duration = Duration::from_secs(100 * 365 * 24 * 3600);

/// Task tokens stored in PostgreSQL. Cheap to clone; holds no state of its
/// own, so any number of processes can use the same database.
#[derive(Debug, Clone)]
pub struct TokenStore {
    pool: PgPool,
}

impl TokenStore {
    /// Builds a store on the pool of `store`. `store` must have been migrated
    /// ([`PgStore::connect`] does it).
    pub fn new(store: &PgStore) -> Self {
        Self {
            pool: store.pool().clone(),
        }
    }

    /// Mints a fresh token bound to `(user_id, task_id)` that expires after
    /// `ttl`.
    pub async fn issue(&self, user_id: &str, task_id: &str, ttl: Duration) -> Result<String> {
        if ttl > MAX_TTL {
            return Err(Error::TtlOutOfRange(ttl));
        }
        let token = generate()?;
        sqlx::query(
            "INSERT INTO task_tokens (token_hash, user_id, task_id, expires_at)
			 VALUES ($1, $2, $3, NOW() + make_interval(secs => $4::double precision))",
        )
        .bind(hash(&token))
        .bind(user_id)
        .bind(task_id)
        .bind(ttl.as_secs_f64())
        .execute(&self.pool)
        .await
        .map_err(query_err("issue"))?;
        tracing::debug!(task_id, "task token issued");
        Ok(token)
    }

    /// Returns the bound identity if the token is known and unexpired.
    pub async fn resolve(&self, token: &str) -> Result<Option<Claims>> {
        if !looks_like_token(token) {
            return Ok(None);
        }
        let row: Option<(String, String)> = sqlx::query_as(
            "SELECT user_id, task_id FROM task_tokens
			 WHERE token_hash = $1 AND expires_at > NOW()",
        )
        .bind(hash(token))
        .fetch_optional(&self.pool)
        .await
        .map_err(query_err("resolve"))?;
        Ok(row.map(|(user_id, task_id)| Claims { user_id, task_id }))
    }

    /// Removes the token. Idempotent: an unknown token is not an error.
    pub async fn revoke(&self, token: &str) -> Result<()> {
        if !looks_like_token(token) {
            return Ok(());
        }
        sqlx::query("DELETE FROM task_tokens WHERE token_hash = $1")
            .bind(hash(token))
            .execute(&self.pool)
            .await
            .map_err(query_err("revoke"))?;
        Ok(())
    }

    /// Deletes expired tokens and returns how many were removed. The Go
    /// store never did this; call it from a periodic job.
    pub async fn purge_expired(&self) -> Result<u64> {
        let done = sqlx::query("DELETE FROM task_tokens WHERE expires_at <= NOW()")
            .execute(&self.pool)
            .await
            .map_err(query_err("purge expired"))?;
        Ok(done.rows_affected())
    }
}

fn query_err(context: &'static str) -> impl FnOnce(sqlx::Error) -> Error {
    move |source| Error::Query { context, source }
}

/// Cheap shape check so garbage never reaches the database.
fn looks_like_token(token: &str) -> bool {
    token.starts_with(PREFIX) && token.len() <= PREFIX.len() + 4 * RAW_LEN
}

/// A fresh random token: [`PREFIX`] + base64url (no padding) of 32 bytes.
fn generate() -> Result<String> {
    let mut raw = [0_u8; RAW_LEN];
    getrandom::fill(&mut raw)?;
    Ok(format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(raw)))
}

/// Hex SHA-256 of a token, the only form that is stored.
fn hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_tokens_have_prefix_and_expected_length() {
        let token = generate().unwrap();
        assert!(token.starts_with(PREFIX));
        // 32 bytes -> 43 base64url characters without padding.
        assert_eq!(token.len(), PREFIX.len() + 43);
        assert!(looks_like_token(&token));
    }

    #[test]
    fn generated_tokens_are_unique() {
        assert_ne!(generate().unwrap(), generate().unwrap());
    }

    #[test]
    fn hash_is_stable_hex_sha256() {
        assert_eq!(
            hash("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn shape_check_rejects_foreign_and_oversized_tokens() {
        assert!(looks_like_token("fbtask_does-not-exist"));
        assert!(!looks_like_token("Bearer abc"));
        assert!(!looks_like_token(""));
        assert!(!looks_like_token(&format!(
            "{PREFIX}{}",
            "a".repeat(10_000)
        )));
    }

    #[tokio::test]
    async fn oversized_ttl_is_rejected_before_any_query() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://u:p@127.0.0.1:1/db")
            .unwrap();
        let store = TokenStore::new(&PgStore::from_pool(pool));
        let err = store
            .issue("u", "t", Duration::from_secs(u64::MAX))
            .await
            .unwrap_err();
        assert!(matches!(err, Error::TtlOutOfRange(_)), "{err}");
    }

    #[tokio::test]
    async fn malformed_tokens_resolve_to_none_without_a_database() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://u:p@127.0.0.1:1/db")
            .unwrap();
        let store = TokenStore::new(&PgStore::from_pool(pool));
        assert_eq!(store.resolve("nope").await.unwrap(), None);
        store.revoke("nope").await.unwrap();
    }
}
