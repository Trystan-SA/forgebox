use async_trait::async_trait;

use crate::error::Result;

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait ClaudeTokenStore: Send + Sync {
    async fn save_claude_token(&self, user_id: &str, token_sealed: &str) -> Result<()>;

    async fn claude_token(&self, user_id: &str) -> Result<Option<String>>;

    async fn delete_claude_token(&self, user_id: &str) -> Result<bool>;
}
