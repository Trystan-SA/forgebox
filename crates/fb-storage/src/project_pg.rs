use async_trait::async_trait;
use sqlx::postgres::PgRow;

use crate::error::{Error, Result};
use crate::project::{Addition, Project, ProjectStore};
use crate::rows::{get, trusted};
use crate::store::PgStore;
use crate::work::Removal;

const PROJECT_COLUMNS: &str = "id, name, repository, created_by, created_at, updated_at";

fn project(row: &PgRow) -> Result<Project> {
    const C: &str = "scan project";
    Ok(Project {
        id: get(row, "id", C)?,
        name: get(row, "name", C)?,
        repository: get(row, "repository", C)?,
        created_by: get(row, "created_by", C)?,
        created_at: get(row, "created_at", C)?,
        updated_at: get(row, "updated_at", C)?,
    })
}

#[async_trait]
impl ProjectStore for PgStore {
    async fn create_project(&self, project: &Project) -> Result<Addition> {
        let sql = format!(
            "INSERT INTO projects ({PROJECT_COLUMNS}) VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (repository) DO NOTHING"
        );
        let done = sqlx::query(trusted(&sql))
            .bind(&project.id)
            .bind(&project.name)
            .bind(&project.repository)
            .bind(&project.created_by)
            .bind(project.created_at)
            .bind(project.updated_at)
            .execute(&self.pool)
            .await
            .map_err(Error::query("create project"))?;
        Ok(if done.rows_affected() > 0 {
            Addition::Added
        } else {
            Addition::Duplicate
        })
    }

    async fn get_project(&self, id: &str) -> Result<Option<Project>> {
        let sql = format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE id = $1");
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("get project"))?;
        row.as_ref().map(project).transpose()
    }

    async fn list_projects(&self) -> Result<Vec<Project>> {
        let sql = format!("SELECT {PROJECT_COLUMNS} FROM projects ORDER BY created_at, id");
        let rows = sqlx::query(trusted(&sql))
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list projects"))?;
        rows.iter().map(project).collect()
    }

    async fn delete_project(&self, id: &str) -> Result<Removal> {
        let deleted = sqlx::query(
            "DELETE FROM projects
             WHERE id = $1
               AND NOT EXISTS (SELECT 1 FROM units_of_work WHERE project_id = $1)
               AND NOT EXISTS (SELECT 1 FROM factories WHERE project_id = $1)",
        )
        .bind(id)
        .execute(&self.pool)
        .await;
        match deleted {
            Ok(done) if done.rows_affected() > 0 => Ok(Removal::Removed),
            Ok(_) => Ok(if self.get_project(id).await?.is_some() {
                Removal::InUse
            } else {
                Removal::Missing
            }),
            Err(sqlx::Error::Database(db)) if db.is_foreign_key_violation() => Ok(Removal::InUse),
            Err(source) => Err(Error::Query {
                context: "delete project",
                source,
            }),
        }
    }
}
