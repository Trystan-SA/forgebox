use std::fmt;

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::error::Result;
use crate::project::Addition;

#[derive(Clone, PartialEq, Eq)]
pub struct GitHubApp {
    pub id: String,
    pub app_id: i64,
    pub slug: String,
    pub name: String,
    pub owner: String,
    pub client_id: String,
    pub html_url: String,
    pub pem_sealed: String,
    pub client_secret_sealed: String,
    pub webhook_secret_sealed: String,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
}

impl fmt::Debug for GitHubApp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitHubApp")
            .field("id", &self.id)
            .field("app_id", &self.app_id)
            .field("slug", &self.slug)
            .field("name", &self.name)
            .field("owner", &self.owner)
            .field("created_by", &self.created_by)
            .field("created_at", &self.created_at)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait GitHubAppStore: Send + Sync {
    async fn create_github_app(&self, app: &GitHubApp) -> Result<Addition>;

    async fn list_github_apps(&self) -> Result<Vec<GitHubApp>>;

    async fn delete_github_app(&self, id: &str) -> Result<bool>;
}

#[derive(Clone, PartialEq, Eq)]
pub struct GitHubConnection {
    pub id: String,
    pub github_id: i64,
    pub login: String,
    pub token_sealed: String,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
}

impl fmt::Debug for GitHubConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitHubConnection")
            .field("id", &self.id)
            .field("login", &self.login)
            .field("created_by", &self.created_by)
            .field("created_at", &self.created_at)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait GitHubConnectionStore: Send + Sync {
    async fn save_github_connection(&self, connection: &GitHubConnection) -> Result<()>;

    async fn list_github_connections(&self) -> Result<Vec<GitHubConnection>>;

    async fn delete_github_connection(&self, id: &str) -> Result<bool>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_leaves_out_the_sealed_token() {
        let connection = GitHubConnection {
            id: "c1".to_owned(),
            github_id: 99,
            login: "ana".to_owned(),
            token_sealed: "sealed-token".to_owned(),
            created_by: "ana".to_owned(),
            created_at: Utc::now(),
        };
        let shown = format!("{connection:?}");
        assert!(shown.contains("ana"), "{shown}");
        assert!(!shown.contains("sealed-token"), "{shown}");
    }

    #[test]
    fn debug_leaves_out_the_sealed_secrets_and_the_client_id() {
        let app = GitHubApp {
            id: "g1".to_owned(),
            app_id: 4242,
            slug: "forgebox-ab12cd".to_owned(),
            name: "ForgeBox-ab12cd".to_owned(),
            owner: "acme".to_owned(),
            client_id: "Iv23liClient".to_owned(),
            html_url: "https://github.com/apps/forgebox-ab12cd".to_owned(),
            pem_sealed: "sealed-pem".to_owned(),
            client_secret_sealed: "sealed-client".to_owned(),
            webhook_secret_sealed: "sealed-hook".to_owned(),
            created_by: "ana".to_owned(),
            created_at: Utc::now(),
        };
        let shown = format!("{app:?}");
        assert!(shown.contains("forgebox-ab12cd"), "{shown}");
        for hidden in ["sealed-pem", "sealed-client", "sealed-hook", "Iv23liClient"] {
            assert!(!shown.contains(hidden), "{shown}");
        }
    }
}
