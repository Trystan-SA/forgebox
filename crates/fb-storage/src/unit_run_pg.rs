use async_trait::async_trait;
use fb_workbench::{Meter, Quota};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use sqlx::postgres::PgRow;
use uuid::Uuid;

use crate::error::{Error, Result};
use crate::rows::{get, opt_time, trusted};
use crate::store::PgStore;
use crate::unit_journal_pg::{advance_on, enter_exit_on, transition_on};
use crate::unit_run::{
    Given, LineAnswer, Progress, RunEnd, RunStatus, Signal, Then, UnitRun, UnitRuns,
};
use crate::work::UnitState;

const RUN_COLUMNS: &str = "id, unit_id, factory_id, line_id, line_name, exit_id, model, status, activity, \
    sandbox_id, turns, tool_calls, paused, input_tokens, cache_read_tokens, cache_write_tokens, \
    output_tokens, context_tokens, context_window, cost_usd, error, started_at, ended_at, \
    given_answer, given_changes, given_chain, quota";

fn listed_columns() -> String {
    RUN_COLUMNS.replace(
        "given_answer, given_changes, given_chain",
        "'' AS given_answer, '' AS given_changes, '' AS given_chain",
    )
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct StoredChain {
    pub(crate) origin: String,
    pub(crate) answers: Vec<LineAnswer>,
}

pub(crate) fn chain_text(origin: &str, answers: &[LineAnswer]) -> Result<String> {
    serde_json::to_string(&StoredChain {
        origin: origin.to_owned(),
        answers: answers.to_vec(),
    })
    .map_err(|err| Error::data("run chain", err.to_string()))
}

pub(crate) fn stored_chain(raw: &str) -> Result<StoredChain> {
    if raw.is_empty() {
        return Ok(StoredChain::default());
    }
    serde_json::from_str(raw).map_err(|err| Error::data("run chain", err.to_string()))
}

fn stored_quota(raw: &str) -> Result<Option<Quota>> {
    if raw.is_empty() {
        return Ok(None);
    }
    serde_json::from_str(raw).map_err(|err| Error::data("run quota", err.to_string()))
}

fn quota_column(quota: Option<Quota>) -> Result<String> {
    let Some(quota) = quota else {
        return Ok(String::new());
    };
    serde_json::to_string(&quota).map_err(|err| Error::data("run quota", err.to_string()))
}

fn run(row: &PgRow) -> Result<UnitRun> {
    const C: &str = "scan run";
    let chain = stored_chain(&get::<String>(row, "given_chain", C)?)?;
    Ok(UnitRun {
        id: get(row, "id", C)?,
        unit_id: get(row, "unit_id", C)?,
        factory_id: get(row, "factory_id", C)?,
        line_id: get(row, "line_id", C)?,
        line_name: get(row, "line_name", C)?,
        exit_id: get(row, "exit_id", C)?,
        model: get(row, "model", C)?,
        status: RunStatus::parse(&get::<String>(row, "status", C)?)?,
        paused: get(row, "paused", C)?,
        activity: get(row, "activity", C)?,
        sandbox_id: get(row, "sandbox_id", C)?,
        given: Given {
            answer: get(row, "given_answer", C)?,
            changes: get(row, "given_changes", C)?,
            origin: chain.origin,
            answers: chain.answers,
        },
        meter: Meter {
            turns: get(row, "turns", C)?,
            tool_calls: get(row, "tool_calls", C)?,
            input_tokens: get(row, "input_tokens", C)?,
            cache_read_tokens: get(row, "cache_read_tokens", C)?,
            cache_write_tokens: get(row, "cache_write_tokens", C)?,
            output_tokens: get(row, "output_tokens", C)?,
            context_tokens: get(row, "context_tokens", C)?,
            context_window: get(row, "context_window", C)?,
            cost_usd: get(row, "cost_usd", C)?,
            quota: stored_quota(&get::<String>(row, "quota", C)?)?,
        },
        error: get(row, "error", C)?,
        started_at: get(row, "started_at", C)?,
        ended_at: opt_time(row, "ended_at", C)?,
    })
}

const ARRIVAL: &str = "SELECT COALESCE(MAX(j.seq), 0) AS arrival FROM unit_journal j
     WHERE j.unit_id = u.id
       AND (j.kind IN ('received', 'sent', 'moved')
            OR (j.kind = 'state' AND j.to_state = 'in_progress'))";

async fn claim_on(conn: &mut PgConnection, unit_id: Option<&str>) -> Result<Option<UnitRun>> {
    let sql = format!(
        "INSERT INTO unit_runs (id, unit_id, factory_id, line_id, line_name, exit_id, model,
                                arrival, status, started_at, reported_at, given_answer,
                                given_changes, given_chain)
         SELECT $1, u.id, u.factory_id, u.line_id, COALESCE(x.name, l.name), COALESCE(x.id, ''),
                COALESCE(x.model, l.model), a.arrival, 'running', NOW(), NOW(),
                COALESCE(src.given_answer, ''),
                COALESCE(c.changes, src.given_changes, last.changes, ''),
                COALESCE(c.chain, src.given_chain, last.chain, '')
         FROM units_of_work u
         JOIN factory_lines l
           ON l.factory_id = u.factory_id AND l.automation_id = u.line_id
         CROSS JOIN LATERAL (
             {ARRIVAL}
         ) a
         LEFT JOIN unit_journal jr ON jr.seq = a.arrival
         LEFT JOIN unit_replays p ON p.record_id = jr.id
         LEFT JOIN unit_runs src ON src.id = p.run_id
         LEFT JOIN unit_continuations c ON c.record_id = jr.id
         LEFT JOIN factory_exits x
           ON x.factory_id = u.factory_id AND x.id = u.node_id AND x.kind = 'pull_request'
          AND x.harness IN ('', 'claude_code')
         LEFT JOIN LATERAL (
             SELECT COALESCE(p.left_changes, p.given_changes) AS changes,
                    COALESCE(p.left_chain, p.given_chain) AS chain
             FROM unit_runs p
             WHERE p.unit_id = u.id AND u.node_id <> ''
               AND (p.exit_id <> '' OR (p.status = 'succeeded' AND p.left_changes IS NOT NULL))
             ORDER BY p.started_at DESC LIMIT 1
         ) last ON TRUE
         WHERE u.place = 'factory' AND u.state = 'in_progress'
           AND (x.id IS NOT NULL
                OR (u.node_id = '' AND l.kind = 'agent' AND l.harness = 'claude_code'))
           AND ($2::text IS NULL OR u.id = $2)
           AND NOT EXISTS (SELECT 1 FROM unit_runs r WHERE r.unit_id = u.id
                           AND (r.arrival = a.arrival OR r.status = 'running'))
         ORDER BY u.updated_at
         LIMIT 1
         ON CONFLICT DO NOTHING
         RETURNING {RUN_COLUMNS}"
    );
    let row = sqlx::query(trusted(&sql))
        .bind(Uuid::new_v4().to_string())
        .bind(unit_id)
        .fetch_optional(conn)
        .await
        .map_err(Error::query("claim a run"))?;
    row.as_ref().map(run).transpose()
}

struct Held {
    unit_id: String,
    actor: String,
    wanted: bool,
}

async fn holder(conn: &mut PgConnection, run_id: &str) -> Result<Option<Held>> {
    const C: &str = "read the unit of a run";
    let locked = sqlx::query(
        "SELECT u.id FROM units_of_work u JOIN unit_runs r ON r.unit_id = u.id
         WHERE r.id = $1 AND r.status = 'running' FOR UPDATE OF u",
    )
    .bind(run_id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(Error::query(C))?;
    if locked.is_none() {
        return Ok(None);
    }
    let sql = format!(
        "SELECT u.id AS unit_id, r.line_name,
                (u.place = 'factory' AND u.state = 'in_progress' AND u.line_id = r.line_id
                 AND r.arrival = ({ARRIVAL})) AS wanted
         FROM unit_runs r JOIN units_of_work u ON u.id = r.unit_id
         WHERE r.id = $1"
    );
    let row = sqlx::query(trusted(&sql))
        .bind(run_id)
        .fetch_one(conn)
        .await
        .map_err(Error::query(C))?;
    Ok(Some(Held {
        unit_id: get(&row, "unit_id", C)?,
        actor: get(&row, "line_name", C)?,
        wanted: get(&row, "wanted", C)?,
    }))
}

async fn follow_on(conn: &mut PgConnection, held: &Held, then: &Then) -> Result<Option<UnitRun>> {
    let (id, actor) = (held.unit_id.as_str(), held.actor.as_str());
    match then {
        Then::Nothing => {}
        Then::Run(line) => {
            if advance_on(conn, id, line, actor).await?.is_some() {
                return claim_on(conn, Some(id)).await;
            }
        }
        Then::MoveAndWait(line, reason) => {
            if advance_on(conn, id, line, actor).await?.is_some() {
                transition_on(conn, id, actor, UnitState::Waiting, reason).await?;
            }
        }
        Then::Wait(reason) => {
            transition_on(conn, id, actor, UnitState::Waiting, reason).await?;
        }
        Then::Stall(cause) => {
            transition_on(conn, id, actor, UnitState::Stalled, cause).await?;
        }
        Then::Deliver(exit_id) => {
            if enter_exit_on(conn, id, exit_id, actor).await? {
                return claim_on(conn, Some(id)).await;
            }
        }
        Then::Reject(reason) => {
            transition_on(conn, id, actor, UnitState::Rejected, reason).await?;
        }
        Then::Done(reason) => {
            transition_on(conn, id, actor, UnitState::Done, reason).await?;
        }
    }
    Ok(None)
}

#[async_trait]
impl UnitRuns for PgStore {
    async fn changes_of(&self, unit_id: &str) -> Result<Option<String>> {
        let changes: Option<String> = sqlx::query_scalar(
            "SELECT CASE WHEN exit_id = '' THEN left_changes ELSE given_changes END
             FROM unit_runs WHERE unit_id = $1 AND status = 'succeeded'
             ORDER BY started_at DESC, id DESC LIMIT 1",
        )
        .bind(unit_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("read the changes of a unit"))?;
        Ok(changes.filter(|changes| !changes.trim().is_empty()))
    }

    async fn claim_run<'a>(&self, unit_id: Option<&'a str>) -> Result<Option<UnitRun>> {
        let mut conn = self
            .pool
            .acquire()
            .await
            .map_err(Error::query("claim a run"))?;
        claim_on(&mut conn, unit_id).await
    }

    async fn keep_given(&self, id: &str, given: &Given) -> Result<()> {
        let chain = chain_text(&given.origin, &given.answers)?;
        sqlx::query(
            "UPDATE unit_runs SET given_answer = $2, given_changes = $3, given_chain = $4
             WHERE id = $1",
        )
        .bind(id)
        .bind(&given.answer)
        .bind(&given.changes)
        .bind(chain)
        .execute(&self.pool)
        .await
        .map_err(Error::query("keep what a run was given"))?;
        Ok(())
    }

    async fn keep_left(&self, id: &str, left: &Given) -> Result<()> {
        let chain = chain_text(&left.origin, &left.answers)?;
        sqlx::query("UPDATE unit_runs SET left_changes = $2, left_chain = $3 WHERE id = $1")
            .bind(id)
            .bind(&left.changes)
            .bind(chain)
            .execute(&self.pool)
            .await
            .map_err(Error::query("keep what a run left"))?;
        Ok(())
    }

    async fn report_run(&self, id: &str, progress: &Progress) -> Result<Signal> {
        let meter = &progress.meter;
        let sql = format!(
            "UPDATE unit_runs r SET
                 model = CASE WHEN $2 = '' THEN r.model ELSE $2 END,
                 activity = $3, sandbox_id = $4, turns = $5, tool_calls = $6,
                 input_tokens = $7, cache_read_tokens = $8, cache_write_tokens = $9,
                 output_tokens = $10, context_tokens = $11, context_window = $12,
                 cost_usd = $13, quota = $14, reported_at = NOW()
             FROM units_of_work u
             WHERE r.id = $1 AND r.status = 'running' AND u.id = r.unit_id
               AND u.place = 'factory' AND u.state = 'in_progress' AND u.line_id = r.line_id
               AND r.arrival = ({ARRIVAL})
             RETURNING r.paused"
        );
        let paused: Option<bool> = sqlx::query_scalar(trusted(&sql))
            .bind(id)
            .bind(&progress.model)
            .bind(&progress.activity)
            .bind(&progress.sandbox_id)
            .bind(meter.turns)
            .bind(meter.tool_calls)
            .bind(meter.input_tokens)
            .bind(meter.cache_read_tokens)
            .bind(meter.cache_write_tokens)
            .bind(meter.output_tokens)
            .bind(meter.context_tokens)
            .bind(meter.context_window)
            .bind(meter.cost_usd)
            .bind(quota_column(meter.quota)?)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("report a run"))?;
        Ok(match paused {
            None => Signal::Stop,
            Some(true) => Signal::Pause,
            Some(false) => Signal::Proceed,
        })
    }

    async fn set_paused(&self, unit_id: &str, paused: bool) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE unit_runs SET paused = $2 WHERE unit_id = $1 AND status = 'running'",
        )
        .bind(unit_id)
        .bind(paused)
        .execute(&self.pool)
        .await
        .map_err(Error::query("pause a run"))?;
        Ok(done.rows_affected() == 1)
    }

    async fn finish_run(&self, id: &str, finish: &RunEnd) -> Result<Option<UnitRun>> {
        const C: &str = "finish a run";
        let mut tx = self.pool.begin().await.map_err(Error::query(C))?;
        let held = holder(&mut tx, id).await?;
        let status = match &held {
            Some(held) if held.wanted => finish.status,
            _ => RunStatus::Stopped,
        };
        let meter = &finish.meter;
        let paused: Option<bool> = sqlx::query_scalar(
            "UPDATE unit_runs SET
                 status = $2, error = $3, activity = '', turns = $4, tool_calls = $5,
                 input_tokens = $6, cache_read_tokens = $7, cache_write_tokens = $8,
                 output_tokens = $9, context_tokens = $10, context_window = $11,
                 cost_usd = $12, quota = $13, ended_at = NOW()
             WHERE id = $1 AND status = 'running'
             RETURNING paused",
        )
        .bind(id)
        .bind(status.as_str())
        .bind(&finish.error)
        .bind(meter.turns)
        .bind(meter.tool_calls)
        .bind(meter.input_tokens)
        .bind(meter.cache_read_tokens)
        .bind(meter.cache_write_tokens)
        .bind(meter.output_tokens)
        .bind(meter.context_tokens)
        .bind(meter.context_window)
        .bind(meter.cost_usd)
        .bind(quota_column(meter.quota)?)
        .fetch_optional(&mut *tx)
        .await
        .map_err(Error::query(C))?;
        let mut next = match (held, paused) {
            (Some(held), Some(_)) if held.wanted => follow_on(&mut tx, &held, &finish.then).await?,
            _ => None,
        };
        if let Some(next) = next.as_mut().filter(|_| paused == Some(true)) {
            sqlx::query("UPDATE unit_runs SET paused = TRUE WHERE id = $1")
                .bind(&next.id)
                .execute(&mut *tx)
                .await
                .map_err(Error::query(C))?;
            next.paused = true;
        }
        tx.commit().await.map_err(Error::query(C))?;
        Ok(next)
    }

    async fn lose_runs(&self, unreported_secs: i64, error: &str) -> Result<Vec<UnitRun>> {
        const C: &str = "find lost runs";
        let stale = "status = 'running'
               AND reported_at < NOW() - make_interval(secs => $1::double precision)";
        let find = format!("SELECT id FROM unit_runs WHERE {stale}");
        let ids: Vec<String> = sqlx::query_scalar(trusted(&find))
            .bind(unreported_secs)
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query(C))?;
        let lose = format!(
            "UPDATE unit_runs SET status = 'failed', error = $3, activity = '', ended_at = NOW()
             WHERE {stale} AND id = $2 RETURNING {RUN_COLUMNS}"
        );
        let mut lost = Vec::new();
        for id in ids {
            let mut tx = self.pool.begin().await.map_err(Error::query(C))?;
            let held = holder(&mut tx, &id).await?;
            let row = sqlx::query(trusted(&lose))
                .bind(unreported_secs)
                .bind(&id)
                .bind(error)
                .fetch_optional(&mut *tx)
                .await
                .map_err(Error::query(C))?;
            let Some(row) = row else { continue };
            lost.push(run(&row)?);
            if let Some(held) = held.filter(|held| held.wanted) {
                follow_on(&mut tx, &held, &Then::Stall(error.to_owned())).await?;
            }
            tx.commit().await.map_err(Error::query(C))?;
        }
        Ok(lost)
    }

    async fn list_runs(&self, unit_id: &str) -> Result<Vec<UnitRun>> {
        let sql = format!(
            "SELECT {} FROM unit_runs WHERE unit_id = $1 ORDER BY arrival, started_at",
            listed_columns()
        );
        let rows = sqlx::query(trusted(&sql))
            .bind(unit_id)
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list runs"))?;
        rows.iter().map(run).collect()
    }
}
