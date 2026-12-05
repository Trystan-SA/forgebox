//! Tasks, sessions, transcripts, audit log and users.
//!
//! Faithful to `storage.go`, including which columns each query reads and
//! writes (for example `get_task` does not read `session_id`, and
//! `update_task` does not write `started_at`).

use async_trait::async_trait;
use chrono::Utc;
use fb_sdk::{
    AuditEntry, AuditFilter, AuditStore, Message, SessionFilter, SessionRecord, SessionStore,
    TaskFilter, TaskRecord, TaskStore, UserRecord, UserStore,
};
use sqlx::{Postgres, QueryBuilder, Row, postgres::PgRow};
use uuid::Uuid;

use crate::codec::{
    decode_list, encode_tool_calls, encode_tool_results, narrow, parse_task_status,
};
use crate::error::{Error, Result};
use crate::rows::{get, require, text};
use crate::store::PgStore;

fn push_limit(qb: &mut QueryBuilder<Postgres>, limit: i64) {
    if limit > 0 {
        qb.push(" LIMIT ").push_bind(limit);
    }
}

pub(crate) fn list_tasks_query(filter: &TaskFilter) -> QueryBuilder<Postgres> {
    let mut qb = QueryBuilder::new(
        "SELECT id, status, prompt, provider, model, user_id, cost, created_at FROM tasks WHERE 1=1",
    );
    if let Some(user_id) = &filter.user_id {
        qb.push(" AND user_id = ").push_bind(user_id.clone());
    }
    if let Some(status) = filter.status {
        qb.push(" AND status = ")
            .push_bind(status.as_str().to_owned());
    }
    qb.push(" ORDER BY created_at DESC");
    push_limit(&mut qb, filter.limit);
    qb
}

fn task_summary(row: &PgRow) -> Result<TaskRecord> {
    const C: &str = "scan task";
    Ok(TaskRecord {
        id: get(row, "id", C)?,
        status: parse_task_status(&get::<String>(row, "status", C)?)?,
        prompt: get(row, "prompt", C)?,
        provider: text(row, "provider", C)?,
        model: text(row, "model", C)?,
        user_id: text(row, "user_id", C)?,
        cost: get::<Option<f64>>(row, "cost", C)?.unwrap_or_default(),
        created_at: get(row, "created_at", C)?,
        ..TaskRecord::default()
    })
}

#[async_trait]
impl TaskStore for PgStore {
    async fn create_task(&self, task: &TaskRecord) -> fb_sdk::Result<()> {
        sqlx::query(
            "INSERT INTO tasks (id, status, prompt, provider, model, user_id, session_id, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(&task.id)
        .bind(task.status.as_str())
        .bind(&task.prompt)
        .bind(&task.provider)
        .bind(&task.model)
        .bind(&task.user_id)
        .bind(&task.session_id)
        .bind(task.created_at)
        .execute(&self.pool)
        .await
        .map_err(Error::query("create task"))?;
        Ok(())
    }

    async fn get_task(&self, id: &str) -> fb_sdk::Result<TaskRecord> {
        const C: &str = "get task";
        let row = sqlx::query(
            "SELECT id, status, prompt, result, provider, model, user_id, cost, tokens_in, tokens_out, error, created_at
             FROM tasks WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query(C))?;
        let row = require(row, "task")?;
        Ok(TaskRecord {
            id: get(&row, "id", C)?,
            status: parse_task_status(&get::<String>(&row, "status", C)?)?,
            prompt: get(&row, "prompt", C)?,
            result: text(&row, "result", C)?,
            provider: text(&row, "provider", C)?,
            model: text(&row, "model", C)?,
            user_id: text(&row, "user_id", C)?,
            cost: get::<Option<f64>>(&row, "cost", C)?.unwrap_or_default(),
            tokens_in: i64::from(get::<Option<i32>>(&row, "tokens_in", C)?.unwrap_or_default()),
            tokens_out: i64::from(get::<Option<i32>>(&row, "tokens_out", C)?.unwrap_or_default()),
            error: text(&row, "error", C)?,
            created_at: get(&row, "created_at", C)?,
            ..TaskRecord::default()
        })
    }

    async fn update_task(&self, task: &TaskRecord) -> fb_sdk::Result<()> {
        let tokens_in = narrow("tokens_in", task.tokens_in)?;
        let tokens_out = narrow("tokens_out", task.tokens_out)?;
        sqlx::query(
            "UPDATE tasks SET status=$1, result=$2, cost=$3, tokens_in=$4, tokens_out=$5, error=$6, completed_at=$7
             WHERE id=$8",
        )
        .bind(task.status.as_str())
        .bind(&task.result)
        .bind(task.cost)
        .bind(tokens_in)
        .bind(tokens_out)
        .bind(&task.error)
        .bind(task.completed_at)
        .bind(&task.id)
        .execute(&self.pool)
        .await
        .map_err(Error::query("update task"))?;
        Ok(())
    }

    async fn list_tasks(&self, filter: &TaskFilter) -> fb_sdk::Result<Vec<TaskRecord>> {
        let rows = list_tasks_query(filter)
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list tasks"))?;
        Ok(rows.iter().map(task_summary).collect::<Result<_>>()?)
    }
}

fn session_row(row: &PgRow) -> Result<SessionRecord> {
    const C: &str = "scan session";
    Ok(SessionRecord {
        id: get(row, "id", C)?,
        user_id: get(row, "user_id", C)?,
        provider: text(row, "provider", C)?,
        model: text(row, "model", C)?,
        created_at: get(row, "created_at", C)?,
        updated_at: get(row, "updated_at", C)?,
    })
}

pub(crate) fn list_sessions_query(filter: &SessionFilter) -> QueryBuilder<Postgres> {
    let mut qb = QueryBuilder::new(
        "SELECT id, user_id, provider, model, created_at, updated_at FROM sessions WHERE 1=1",
    );
    if let Some(user_id) = &filter.user_id {
        qb.push(" AND user_id = ").push_bind(user_id.clone());
    }
    qb.push(" ORDER BY updated_at DESC");
    push_limit(&mut qb, filter.limit);
    qb
}

#[async_trait]
impl SessionStore for PgStore {
    async fn create_session(&self, session: &SessionRecord) -> fb_sdk::Result<()> {
        sqlx::query(
            "INSERT INTO sessions (id, user_id, provider, model, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(&session.id)
        .bind(&session.user_id)
        .bind(&session.provider)
        .bind(&session.model)
        .bind(session.created_at)
        .bind(session.updated_at)
        .execute(&self.pool)
        .await
        .map_err(Error::query("create session"))?;
        Ok(())
    }

    async fn get_session(&self, id: &str) -> fb_sdk::Result<SessionRecord> {
        let row = sqlx::query(
            "SELECT id, user_id, provider, model, created_at, updated_at FROM sessions WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("get session"))?;
        Ok(session_row(&require(row, "session")?)?)
    }

    /// Only `updated_at` is written, as in Go.
    async fn update_session(&self, session: &SessionRecord) -> fb_sdk::Result<()> {
        sqlx::query("UPDATE sessions SET updated_at = $1 WHERE id = $2")
            .bind(session.updated_at)
            .bind(&session.id)
            .execute(&self.pool)
            .await
            .map_err(Error::query("update session"))?;
        Ok(())
    }

    async fn list_sessions(&self, filter: &SessionFilter) -> fb_sdk::Result<Vec<SessionRecord>> {
        let rows = list_sessions_query(filter)
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list sessions"))?;
        Ok(rows.iter().map(session_row).collect::<Result<_>>()?)
    }

    async fn append_message(&self, session_id: &str, msg: &Message) -> fb_sdk::Result<()> {
        let tool_calls = encode_tool_calls(&msg.tool_calls)?;
        let tool_results = encode_tool_results(&msg.tool_results)?;
        sqlx::query(
            "INSERT INTO messages (id, session_id, role, content, tool_calls, tool_results, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(session_id)
        .bind(&msg.role)
        .bind(&msg.content)
        .bind(tool_calls)
        .bind(tool_results)
        .bind(Utc::now())
        .execute(&self.pool)
        .await
        .map_err(Error::query("append message"))?;
        Ok(())
    }

    async fn get_transcript(&self, session_id: &str) -> fb_sdk::Result<Vec<Message>> {
        const C: &str = "scan message";
        let rows = sqlx::query(
            "SELECT role, content, tool_calls, tool_results FROM messages WHERE session_id = $1 ORDER BY created_at",
        )
        .bind(session_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query("get transcript"))?;
        let mut messages = Vec::with_capacity(rows.len());
        for row in &rows {
            let tool_calls: Option<String> = get(row, "tool_calls", C)?;
            let tool_results: Option<String> = get(row, "tool_results", C)?;
            messages.push(Message {
                role: get(row, "role", C)?,
                content: text(row, "content", C)?,
                tool_calls: decode_list("decode tool calls", tool_calls.as_deref())?,
                tool_results: decode_list("decode tool results", tool_results.as_deref())?,
            });
        }
        Ok(messages)
    }
}

fn audit_row(row: &PgRow) -> Result<AuditEntry> {
    const C: &str = "scan audit entry";
    Ok(AuditEntry {
        id: get(row, "id", C)?,
        timestamp: get(row, "timestamp", C)?,
        user_id: text(row, "user_id", C)?,
        task_id: text(row, "task_id", C)?,
        action: get(row, "action", C)?,
        tool: text(row, "tool", C)?,
        decision: get(row, "decision", C)?,
        reason: text(row, "reason", C)?,
    })
}

pub(crate) fn list_audit_query(filter: &AuditFilter) -> QueryBuilder<Postgres> {
    let mut qb = QueryBuilder::new(
        "SELECT id, timestamp, user_id, task_id, action, tool, decision, reason FROM audit_log WHERE 1=1",
    );
    if let Some(user_id) = &filter.user_id {
        qb.push(" AND user_id = ").push_bind(user_id.clone());
    }
    if let Some(task_id) = &filter.task_id {
        qb.push(" AND task_id = ").push_bind(task_id.clone());
    }
    qb.push(" ORDER BY timestamp DESC");
    push_limit(&mut qb, filter.limit);
    qb
}

#[async_trait]
impl AuditStore for PgStore {
    async fn log_audit_entry(&self, entry: &AuditEntry) -> fb_sdk::Result<()> {
        sqlx::query(
            "INSERT INTO audit_log (id, timestamp, user_id, task_id, action, tool, decision, reason) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(&entry.id)
        .bind(entry.timestamp)
        .bind(&entry.user_id)
        .bind(&entry.task_id)
        .bind(&entry.action)
        .bind(&entry.tool)
        .bind(&entry.decision)
        .bind(&entry.reason)
        .execute(&self.pool)
        .await
        .map_err(Error::query("log audit entry"))?;
        Ok(())
    }

    async fn list_audit_entries(&self, filter: &AuditFilter) -> fb_sdk::Result<Vec<AuditEntry>> {
        let rows = list_audit_query(filter)
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list audit entries"))?;
        Ok(rows.iter().map(audit_row).collect::<Result<_>>()?)
    }
}

const USER_COLUMNS: &str = "id, name, email, password_hash, role, disabled";

/// `team_ids` is neither read nor written, as in Go.
fn user_row(row: &PgRow) -> Result<UserRecord> {
    const C: &str = "scan user";
    Ok(UserRecord {
        id: get(row, "id", C)?,
        name: get(row, "name", C)?,
        email: text(row, "email", C)?,
        password_hash: get(row, "password_hash", C)?,
        role: get(row, "role", C)?,
        disabled: get(row, "disabled", C)?,
        ..UserRecord::default()
    })
}

#[async_trait]
impl UserStore for PgStore {
    async fn get_user(&self, id: &str) -> fb_sdk::Result<UserRecord> {
        let row = sqlx::query(crate::rows::trusted(&format!(
            "SELECT {USER_COLUMNS} FROM users WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("get user"))?;
        Ok(user_row(&require(row, "user")?)?)
    }

    async fn get_user_by_email(&self, email: &str) -> fb_sdk::Result<UserRecord> {
        let row = sqlx::query(crate::rows::trusted(&format!(
            "SELECT {USER_COLUMNS} FROM users WHERE email = $1"
        )))
        .bind(email)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("get user by email"))?;
        Ok(user_row(&require(row, "user")?)?)
    }

    async fn create_user(&self, user: &UserRecord) -> fb_sdk::Result<()> {
        sqlx::query(
            "INSERT INTO users (id, name, email, password_hash, role, disabled) VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(&user.id)
        .bind(&user.name)
        .bind(&user.email)
        .bind(&user.password_hash)
        .bind(&user.role)
        .bind(user.disabled)
        .execute(&self.pool)
        .await
        .map_err(Error::query("create user"))?;
        Ok(())
    }

    async fn list_users(&self) -> fb_sdk::Result<Vec<UserRecord>> {
        let rows = sqlx::query(crate::rows::trusted(&format!(
            "SELECT {USER_COLUMNS} FROM users ORDER BY name"
        )))
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query("list users"))?;
        Ok(rows.iter().map(user_row).collect::<Result<_>>()?)
    }

    async fn count_users(&self) -> fb_sdk::Result<i64> {
        let row = sqlx::query("SELECT COUNT(*) AS count FROM users")
            .fetch_one(&self.pool)
            .await
            .map_err(Error::query("count users"))?;
        Ok(row.try_get("count").map_err(Error::query("count users"))?)
    }
}

#[cfg(test)]
mod tests {
    use fb_sdk::TaskStatus;

    use super::*;

    #[test]
    fn list_tasks_sql_follows_filter() {
        let cases = [
            (
                TaskFilter::default(),
                "SELECT id, status, prompt, provider, model, user_id, cost, created_at FROM tasks WHERE 1=1 ORDER BY created_at DESC",
            ),
            (
                TaskFilter {
                    user_id: Some("u".into()),
                    status: Some(TaskStatus::Failed),
                    limit: 10,
                    ..TaskFilter::default()
                },
                "SELECT id, status, prompt, provider, model, user_id, cost, created_at FROM tasks WHERE 1=1 AND user_id = $1 AND status = $2 ORDER BY created_at DESC LIMIT $3",
            ),
            (
                TaskFilter {
                    status: Some(TaskStatus::Running),
                    ..TaskFilter::default()
                },
                "SELECT id, status, prompt, provider, model, user_id, cost, created_at FROM tasks WHERE 1=1 AND status = $1 ORDER BY created_at DESC",
            ),
        ];
        for (filter, want) in cases {
            assert_eq!(list_tasks_query(&filter).sql().as_str(), want);
        }
    }

    #[test]
    fn list_sessions_sql_follows_filter() {
        let filter = SessionFilter {
            user_id: Some("u".into()),
            limit: 5,
            ..SessionFilter::default()
        };
        assert_eq!(
            list_sessions_query(&filter).sql().as_str(),
            "SELECT id, user_id, provider, model, created_at, updated_at FROM sessions WHERE 1=1 AND user_id = $1 ORDER BY updated_at DESC LIMIT $2"
        );
        assert!(
            !list_sessions_query(&SessionFilter::default())
                .sql()
                .as_str()
                .contains("LIMIT")
        );
    }

    #[test]
    fn list_audit_sql_follows_filter() {
        let filter = AuditFilter {
            user_id: Some("u".into()),
            task_id: Some("t".into()),
            ..AuditFilter::default()
        };
        assert_eq!(
            list_audit_query(&filter).sql().as_str(),
            "SELECT id, timestamp, user_id, task_id, action, tool, decision, reason FROM audit_log WHERE 1=1 AND user_id = $1 AND task_id = $2 ORDER BY timestamp DESC"
        );
    }
}
