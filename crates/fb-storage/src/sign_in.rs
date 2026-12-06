use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::error::Result;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    pub token_hash: String,
    pub user_id: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait SignInStore: Send + Sync {
    async fn create_sign_in(&self, sign_in: &SignIn) -> Result<()>;

    async fn find_sign_in(&self, token_hash: &str) -> Result<Option<SignIn>>;
}
