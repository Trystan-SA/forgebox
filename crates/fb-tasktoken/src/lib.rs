use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use fb_storage::PgStore;
use sha2::{Digest, Sha256};
use sqlx::PgPool;

pub const PREFIX: &str = "fbtask_";

const RAW_LEN: usize = 32;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("tasktoken: random bytes: {0}")]
    Random(#[from] getrandom::Error),

    #[error("tasktoken: ttl {0:?} out of range")]
    TtlOutOfRange(Duration),

    #[error("tasktoken: {context}: {source}")]
    Query {
        context: &'static str,
        #[source]
        source: sqlx::Error,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claims {
    pub user_id: String,
    pub task_id: String,
}

const MAX_TTL: Duration = Duration::from_secs(100 * 365 * 24 * 3600);

#[derive(Debug, Clone)]
pub struct TokenStore {
    pool: PgPool,
}

impl TokenStore {
    pub fn new(store: &PgStore) -> Self {
        Self {
            pool: store.pool().clone(),
        }
    }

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

fn looks_like_token(token: &str) -> bool {
    token.starts_with(PREFIX) && token.len() <= PREFIX.len() + 4 * RAW_LEN
}

fn generate() -> Result<String> {
    let mut raw = [0_u8; RAW_LEN];
    getrandom::fill(&mut raw)?;
    Ok(format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(raw)))
}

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
