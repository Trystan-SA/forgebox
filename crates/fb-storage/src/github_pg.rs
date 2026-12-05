use async_trait::async_trait;
use sqlx::postgres::PgRow;

use crate::error::{Error, Result};
use crate::github::{GitHubApp, GitHubAppStore};
use crate::project::Addition;
use crate::rows::{get, trusted};
use crate::store::PgStore;

const APP_COLUMNS: &str = "id, app_id, slug, name, owner, client_id, html_url, pem_sealed, \
                           client_secret_sealed, webhook_secret_sealed, created_by, created_at";

fn app(row: &PgRow) -> Result<GitHubApp> {
    const C: &str = "scan GitHub App";
    Ok(GitHubApp {
        id: get(row, "id", C)?,
        app_id: get(row, "app_id", C)?,
        slug: get(row, "slug", C)?,
        name: get(row, "name", C)?,
        owner: get(row, "owner", C)?,
        client_id: get(row, "client_id", C)?,
        html_url: get(row, "html_url", C)?,
        pem_sealed: get(row, "pem_sealed", C)?,
        client_secret_sealed: get(row, "client_secret_sealed", C)?,
        webhook_secret_sealed: get(row, "webhook_secret_sealed", C)?,
        created_by: get(row, "created_by", C)?,
        created_at: get(row, "created_at", C)?,
    })
}

#[async_trait]
impl GitHubAppStore for PgStore {
    async fn create_github_app(&self, app: &GitHubApp) -> Result<Addition> {
        let sql = format!(
            "INSERT INTO github_apps ({APP_COLUMNS})
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
             ON CONFLICT (app_id) DO NOTHING"
        );
        let done = sqlx::query(trusted(&sql))
            .bind(&app.id)
            .bind(app.app_id)
            .bind(&app.slug)
            .bind(&app.name)
            .bind(&app.owner)
            .bind(&app.client_id)
            .bind(&app.html_url)
            .bind(&app.pem_sealed)
            .bind(&app.client_secret_sealed)
            .bind(&app.webhook_secret_sealed)
            .bind(&app.created_by)
            .bind(app.created_at)
            .execute(&self.pool)
            .await
            .map_err(Error::query("create GitHub App"))?;
        Ok(if done.rows_affected() > 0 {
            Addition::Added
        } else {
            Addition::Duplicate
        })
    }

    async fn list_github_apps(&self) -> Result<Vec<GitHubApp>> {
        let sql = format!("SELECT {APP_COLUMNS} FROM github_apps ORDER BY created_at, id");
        let rows = sqlx::query(trusted(&sql))
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list GitHub Apps"))?;
        rows.iter().map(app).collect()
    }

    async fn delete_github_app(&self, id: &str) -> Result<bool> {
        let done = sqlx::query("DELETE FROM github_apps WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(Error::query("delete GitHub App"))?;
        Ok(done.rows_affected() > 0)
    }
}
