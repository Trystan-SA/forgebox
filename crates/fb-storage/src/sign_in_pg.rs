use async_trait::async_trait;
use sqlx::postgres::PgRow;

use crate::error::{Error, Result};
use crate::rows::get;
use crate::sign_in::{SignIn, SignInStore};
use crate::store::PgStore;

fn sign_in(row: &PgRow) -> Result<SignIn> {
    const C: &str = "scan sign-in";
    Ok(SignIn {
        token_hash: get(row, "token_hash", C)?,
        user_id: get(row, "user_id", C)?,
        created_at: get(row, "created_at", C)?,
        expires_at: get(row, "expires_at", C)?,
    })
}

#[async_trait]
impl SignInStore for PgStore {
    async fn create_sign_in(&self, sign_in: &SignIn) -> Result<()> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(Error::query("begin sign-in"))?;
        sqlx::query("DELETE FROM sign_ins WHERE expires_at < $1")
            .bind(sign_in.created_at)
            .execute(&mut *tx)
            .await
            .map_err(Error::query("delete expired sign-ins"))?;
        sqlx::query(
            "INSERT INTO sign_ins (token_hash, user_id, created_at, expires_at)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (token_hash) DO NOTHING",
        )
        .bind(&sign_in.token_hash)
        .bind(&sign_in.user_id)
        .bind(sign_in.created_at)
        .bind(sign_in.expires_at)
        .execute(&mut *tx)
        .await
        .map_err(Error::query("create sign-in"))?;
        tx.commit().await.map_err(Error::query("commit sign-in"))
    }

    async fn find_sign_in(&self, token_hash: &str) -> Result<Option<SignIn>> {
        let row = sqlx::query(
            "SELECT token_hash, user_id, created_at, expires_at FROM sign_ins WHERE token_hash = $1",
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("find sign-in"))?;
        row.as_ref().map(sign_in).transpose()
    }
}
