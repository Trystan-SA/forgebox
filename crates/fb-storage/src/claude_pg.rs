use async_trait::async_trait;

use crate::claude::ClaudeTokenStore;
use crate::error::{Error, Result};
use crate::store::PgStore;

#[async_trait]
impl ClaudeTokenStore for PgStore {
    async fn save_claude_token(&self, user_id: &str, token_sealed: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO claude_tokens (user_id, token_sealed, created_at)
             VALUES ($1, $2, NOW())
             ON CONFLICT (user_id) DO UPDATE
             SET token_sealed = EXCLUDED.token_sealed, created_at = EXCLUDED.created_at",
        )
        .bind(user_id)
        .bind(token_sealed)
        .execute(&self.pool)
        .await
        .map_err(Error::query("save Claude token"))?;
        Ok(())
    }

    async fn claude_token(&self, user_id: &str) -> Result<Option<String>> {
        sqlx::query_scalar("SELECT token_sealed FROM claude_tokens WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("get Claude token"))
    }

    async fn delete_claude_token(&self, user_id: &str) -> Result<bool> {
        let done = sqlx::query("DELETE FROM claude_tokens WHERE user_id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await
            .map_err(Error::query("delete Claude token"))?;
        Ok(done.rows_affected() > 0)
    }
}
