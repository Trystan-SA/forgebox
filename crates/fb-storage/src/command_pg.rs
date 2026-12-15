use async_trait::async_trait;
use chrono::Utc;
use fb_workbench::Command;
use sqlx::postgres::PgRow;

use crate::command::{CommandStore, Kept, ProjectCommand};
use crate::error::{Error, Result};
use crate::rows::{get, trusted};
use crate::store::PgStore;
use crate::work::Removal;

const COMMAND_COLUMNS: &str =
    "id, project_id, name, kind, text, created_by, created_at, updated_at";

fn command(row: &PgRow) -> Result<ProjectCommand> {
    const C: &str = "scan command";
    let (name, kind, text): (String, String, String) = (
        get(row, "name", C)?,
        get(row, "kind", C)?,
        get(row, "text", C)?,
    );
    Ok(ProjectCommand {
        id: get(row, "id", C)?,
        project_id: get(row, "project_id", C)?,
        command: Command::parse(&name, &kind, &text)
            .map_err(|err| Error::data(C, err.to_string()))?,
        created_by: get(row, "created_by", C)?,
        created_at: get(row, "created_at", C)?,
        updated_at: get(row, "updated_at", C)?,
    })
}

fn refused(err: sqlx::Error, context: &'static str) -> Result<Kept> {
    match &err {
        sqlx::Error::Database(db) if db.is_unique_violation() => Ok(Kept::NameTaken),
        sqlx::Error::Database(db) if db.is_foreign_key_violation() => Ok(Kept::Missing),
        _ => Err(Error::Query {
            context,
            source: err,
        }),
    }
}

#[async_trait]
impl CommandStore for PgStore {
    async fn add_command(&self, new: &ProjectCommand) -> Result<Kept> {
        let sql = format!(
            "INSERT INTO project_commands ({COMMAND_COLUMNS})
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)"
        );
        let done = sqlx::query(trusted(&sql))
            .bind(&new.id)
            .bind(&new.project_id)
            .bind(new.command.name())
            .bind(new.command.kind().as_str())
            .bind(new.command.text())
            .bind(&new.created_by)
            .bind(new.created_at)
            .bind(new.updated_at)
            .execute(&self.pool)
            .await;
        match done {
            Ok(_) => Ok(Kept::Kept(new.clone())),
            Err(err) => refused(err, "add command"),
        }
    }

    async fn get_command(&self, project_id: &str, id: &str) -> Result<Option<ProjectCommand>> {
        let sql = format!(
            "SELECT {COMMAND_COLUMNS} FROM project_commands WHERE project_id = $1 AND id = $2"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(project_id)
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("get command"))?;
        row.as_ref().map(command).transpose()
    }

    async fn list_commands(&self, project_id: &str) -> Result<Vec<ProjectCommand>> {
        let sql = format!(
            "SELECT {COMMAND_COLUMNS} FROM project_commands WHERE project_id = $1
             ORDER BY created_at, id"
        );
        let rows = sqlx::query(trusted(&sql))
            .bind(project_id)
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list commands"))?;
        rows.iter().map(command).collect()
    }

    async fn revise_command(&self, project_id: &str, id: &str, revised: &Command) -> Result<Kept> {
        let sql = format!(
            "UPDATE project_commands SET name = $3, kind = $4, text = $5, updated_at = $6
             WHERE project_id = $1 AND id = $2
             RETURNING {COMMAND_COLUMNS}"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(project_id)
            .bind(id)
            .bind(revised.name())
            .bind(revised.kind().as_str())
            .bind(revised.text())
            .bind(Utc::now())
            .fetch_optional(&self.pool)
            .await;
        match row {
            Ok(Some(row)) => command(&row).map(Kept::Kept),
            Ok(None) => Ok(Kept::Missing),
            Err(err) => refused(err, "revise command"),
        }
    }

    async fn remove_command(&self, project_id: &str, id: &str) -> Result<Removal> {
        let done = sqlx::query("DELETE FROM project_commands WHERE project_id = $1 AND id = $2")
            .bind(project_id)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(Error::query("remove command"))?;
        Ok(if done.rows_affected() > 0 {
            Removal::Removed
        } else {
            Removal::Missing
        })
    }
}
