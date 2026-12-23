use async_trait::async_trait;
use fb_workbench::{Event, State, Step, next};
use sqlx::postgres::PgRow;

use crate::error::{Error, Result};
use crate::rows::{get, opt_time, trusted};
use crate::store::PgStore;
use crate::workbench::{Change, Deletion, Outcome, Session, Start, Store};

const COLUMNS: &str = "id, unit_id, agent, state, step, reason, sandbox_id, preview_port, \
     created_by, created_at, updated_at, ended_at, purpose";

const ACTIVE: &str = "state NOT IN ('failed', 'stopped')";

fn parsed<T, E: std::fmt::Display>(
    context: &'static str,
    raw: &str,
    parse: impl FnOnce(&str) -> std::result::Result<T, E>,
) -> Result<T> {
    parse(raw).map_err(|err| Error::data(context, err.to_string()))
}

fn session(row: &PgRow) -> Result<Session> {
    const C: &str = "scan workbench session";
    let step: String = get(row, "step", C)?;
    let port: Option<i32> = get(row, "preview_port", C)?;
    Ok(Session {
        id: get(row, "id", C)?,
        unit_id: get(row, "unit_id", C)?,
        agent: parsed(C, &get::<String>(row, "agent", C)?, str::parse)?,
        purpose: parsed(C, &get::<String>(row, "purpose", C)?, str::parse)?,
        state: parsed(C, &get::<String>(row, "state", C)?, str::parse)?,
        step: if step.is_empty() {
            None
        } else {
            Some(parsed(C, &step, str::parse)?)
        },
        reason: get(row, "reason", C)?,
        sandbox_id: get(row, "sandbox_id", C)?,
        preview_port: port
            .map(|port| {
                u16::try_from(port).map_err(|_| Error::data(C, format!("port {port} out of range")))
            })
            .transpose()?,
        created_by: get(row, "created_by", C)?,
        created_at: get(row, "created_at", C)?,
        updated_at: get(row, "updated_at", C)?,
        ended_at: opt_time(row, "ended_at", C)?,
    })
}

impl PgStore {
    async fn settle_session(&self, id: &str, changed: Option<PgRow>) -> Result<Outcome> {
        if let Some(row) = changed {
            return session(&row).map(Outcome::Done);
        }
        Ok(match self.get_session(id).await? {
            Some(current) => Outcome::Refused(current),
            None => Outcome::Missing,
        })
    }

    async fn active_session_of(&self, unit_id: &str) -> Result<Option<Session>> {
        let sql =
            format!("SELECT {COLUMNS} FROM workbench_sessions WHERE unit_id = $1 AND {ACTIVE}");
        sqlx::query(trusted(&sql))
            .bind(unit_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("get active workbench session"))?
            .as_ref()
            .map(session)
            .transpose()
    }
}

#[async_trait]
impl Store for PgStore {
    async fn start_session(&self, new: &Session) -> Result<Start> {
        let sql = format!(
            "INSERT INTO workbench_sessions ({COLUMNS})
             SELECT $1::text, $2::text, $3::text, $4::text, $5::text, $6::text, $7::text,
                    $8::integer, $9::text, $10::timestamptz, $11::timestamptz, NULL::timestamptz, $12::text
             WHERE EXISTS (SELECT 1 FROM units_of_work
                           WHERE id = $2
                             AND (($12 = 'work' AND place = 'workbench' AND holder = $9)
                                  OR ($12 = 'preview' AND place = 'factory'))
                           FOR SHARE)
             ON CONFLICT (unit_id) WHERE {ACTIVE} DO NOTHING
             RETURNING {COLUMNS}"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(&new.id)
            .bind(&new.unit_id)
            .bind(new.agent.as_str())
            .bind(new.state.as_str())
            .bind(new.step.map_or("", Step::as_str))
            .bind(&new.reason)
            .bind(&new.sandbox_id)
            .bind(new.preview_port.map(i32::from))
            .bind(&new.created_by)
            .bind(new.created_at)
            .bind(new.updated_at)
            .bind(new.purpose.as_str())
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("start workbench session"))?;
        if let Some(row) = row {
            return session(&row).map(Start::Started);
        }
        Ok(match self.active_session_of(&new.unit_id).await? {
            Some(active) => Start::Active(active),
            None => Start::NotOnWorkbench,
        })
    }

    async fn get_session(&self, id: &str) -> Result<Option<Session>> {
        let sql = format!("SELECT {COLUMNS} FROM workbench_sessions WHERE id = $1");
        sqlx::query(trusted(&sql))
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("get workbench session"))?
            .as_ref()
            .map(session)
            .transpose()
    }

    async fn session_of_unit(&self, unit_id: &str) -> Result<Option<Session>> {
        let sql = format!(
            "SELECT {COLUMNS} FROM workbench_sessions WHERE unit_id = $1
             ORDER BY ({ACTIVE}) DESC, created_at DESC, id DESC LIMIT 1"
        );
        sqlx::query(trusted(&sql))
            .bind(unit_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("get workbench session of unit"))?
            .as_ref()
            .map(session)
            .transpose()
    }

    async fn advance_session(&self, id: &str, from: State, change: &Change) -> Result<Outcome> {
        if next(from, Event::StepDone) != Ok(change.state) {
            return Err(Error::data(
                "advance workbench session",
                format!("{from} does not lead to {}", change.state),
            ));
        }
        let sql = format!(
            "UPDATE workbench_sessions
             SET state = $3, step = $4, reason = $5,
                 sandbox_id = COALESCE($6, sandbox_id),
                 preview_port = COALESCE($7, preview_port), updated_at = NOW()
             WHERE id = $1 AND state = $2
             RETURNING {COLUMNS}"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(from.as_str())
            .bind(change.state.as_str())
            .bind(change.step.map_or("", Step::as_str))
            .bind(&change.reason)
            .bind(change.sandbox_id.as_deref())
            .bind(change.preview_port.map(i32::from))
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("advance workbench session"))?;
        self.settle_session(id, row).await
    }

    async fn end_session(
        &self,
        id: &str,
        state: State,
        step: Option<Step>,
        reason: &str,
    ) -> Result<Outcome> {
        if state.is_active() {
            return Err(Error::data(
                "end workbench session",
                format!("{state} is not a final state"),
            ));
        }
        let sql = format!(
            "UPDATE workbench_sessions
             SET state = $2, step = $3, reason = $4, ended_at = NOW(), updated_at = NOW()
             WHERE id = $1 AND {ACTIVE}
             RETURNING {COLUMNS}"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(state.as_str())
            .bind(step.map_or("", Step::as_str))
            .bind(reason)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("end workbench session"))?;
        self.settle_session(id, row).await
    }

    async fn release_sandbox(&self, id: &str) -> Result<Outcome> {
        let sql = format!(
            "UPDATE workbench_sessions SET sandbox_id = '', updated_at = NOW()
             WHERE id = $1 AND NOT ({ACTIVE})
             RETURNING {COLUMNS}"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("release workbench sandbox"))?;
        self.settle_session(id, row).await
    }

    async fn ready_sessions(&self) -> Result<Vec<Session>> {
        let sql = format!(
            "SELECT {COLUMNS} FROM workbench_sessions
             WHERE state = $1 AND sandbox_id <> '' ORDER BY created_at, id"
        );
        sqlx::query(trusted(&sql))
            .bind(State::Ready.as_str())
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list ready workbench sessions"))?
            .iter()
            .map(session)
            .collect()
    }

    async fn sessions_to_destroy(&self) -> Result<Vec<Session>> {
        let sql = format!(
            "SELECT {COLUMNS} FROM workbench_sessions
             WHERE NOT ({ACTIVE}) AND sandbox_id <> '' ORDER BY ended_at, id"
        );
        sqlx::query(trusted(&sql))
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list workbench sandboxes to destroy"))?
            .iter()
            .map(session)
            .collect()
    }

    async fn delete_unit(&self, unit_id: &str, user_id: &str) -> Result<Deletion> {
        const C: &str = "delete unit of work";
        let mut tx = self.pool.begin().await.map_err(Error::query(C))?;
        let unit = sqlx::query("SELECT place, holder FROM units_of_work WHERE id = $1 FOR UPDATE")
            .bind(unit_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        let Some(unit) = unit else {
            return Ok(Deletion::Missing);
        };
        let place: String = get(&unit, "place", C)?;
        let holder: String = get(&unit, "holder", C)?;
        if place != "workbench" || holder != user_id {
            return Ok(Deletion::NotOnWorkbench);
        }
        let held: bool = sqlx::query_scalar(
            "SELECT EXISTS (
                 SELECT 1 FROM workbench_sessions WHERE unit_id = $1 AND sandbox_id <> ''
             )",
        )
        .bind(unit_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(Error::query(C))?;
        if held {
            return Ok(Deletion::SandboxHeld);
        }
        sqlx::query("DELETE FROM workbench_sessions WHERE unit_id = $1")
            .bind(unit_id)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        sqlx::query("DELETE FROM units_of_work WHERE id = $1")
            .bind(unit_id)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        tx.commit().await.map_err(Error::query(C))?;
        Ok(Deletion::Deleted)
    }
}
