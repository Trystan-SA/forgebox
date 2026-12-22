use async_trait::async_trait;
use fb_workbench::Meter;
use sqlx::postgres::PgRow;
use uuid::Uuid;

use crate::error::{Error, Result};
use crate::rows::{get, opt_time, trusted};
use crate::store::PgStore;
use crate::unit_run::{Progress, RunStatus, UnitRun, UnitRuns};

const RUN_COLUMNS: &str = "id, unit_id, factory_id, line_id, line_name, model, status, activity, \
    sandbox_id, turns, tool_calls, input_tokens, cache_read_tokens, cache_write_tokens, \
    output_tokens, context_tokens, context_window, cost_usd, error, started_at, ended_at";

fn run(row: &PgRow) -> Result<UnitRun> {
    const C: &str = "scan run";
    Ok(UnitRun {
        id: get(row, "id", C)?,
        unit_id: get(row, "unit_id", C)?,
        factory_id: get(row, "factory_id", C)?,
        line_id: get(row, "line_id", C)?,
        line_name: get(row, "line_name", C)?,
        model: get(row, "model", C)?,
        status: RunStatus::parse(&get::<String>(row, "status", C)?)?,
        activity: get(row, "activity", C)?,
        sandbox_id: get(row, "sandbox_id", C)?,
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
        },
        error: get(row, "error", C)?,
        started_at: get(row, "started_at", C)?,
        ended_at: opt_time(row, "ended_at", C)?,
    })
}

#[async_trait]
impl UnitRuns for PgStore {
    async fn claim_run<'a>(&self, unit_id: Option<&'a str>) -> Result<Option<UnitRun>> {
        let sql = format!(
            "INSERT INTO unit_runs (id, unit_id, factory_id, line_id, line_name, model, arrival,
                                    status, started_at, reported_at)
             SELECT $1, u.id, u.factory_id, u.line_id, l.name, l.model, a.arrival,
                    'running', NOW(), NOW()
             FROM units_of_work u
             JOIN factory_lines l
               ON l.factory_id = u.factory_id AND l.automation_id = u.line_id
             CROSS JOIN LATERAL (
                 SELECT COALESCE(MAX(j.seq), 0) AS arrival FROM unit_journal j
                 WHERE j.unit_id = u.id
                   AND (j.kind IN ('received', 'sent', 'moved')
                        OR (j.kind = 'state' AND j.to_state = 'in_progress'))
             ) a
             WHERE u.place = 'factory' AND u.state = 'in_progress'
               AND l.kind = 'agent' AND l.harness = 'claude_code'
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
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("claim a run"))?;
        row.as_ref().map(run).transpose()
    }

    async fn report_run(&self, id: &str, progress: &Progress) -> Result<bool> {
        let meter = &progress.meter;
        let done = sqlx::query(
            "UPDATE unit_runs r SET
                 model = CASE WHEN $2 = '' THEN r.model ELSE $2 END,
                 activity = $3, sandbox_id = $4, turns = $5, tool_calls = $6,
                 input_tokens = $7, cache_read_tokens = $8, cache_write_tokens = $9,
                 output_tokens = $10, context_tokens = $11, context_window = $12,
                 cost_usd = $13, reported_at = NOW()
             FROM units_of_work u
             WHERE r.id = $1 AND r.status = 'running' AND u.id = r.unit_id
               AND u.place = 'factory' AND u.state = 'in_progress' AND u.line_id = r.line_id",
        )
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
        .execute(&self.pool)
        .await
        .map_err(Error::query("report a run"))?;
        Ok(done.rows_affected() == 1)
    }

    async fn end_run(
        &self,
        id: &str,
        status: RunStatus,
        error: &str,
        meter: &Meter,
    ) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE unit_runs SET
                 status = $2, error = $3, activity = '', turns = $4, tool_calls = $5,
                 input_tokens = $6, cache_read_tokens = $7, cache_write_tokens = $8,
                 output_tokens = $9, context_tokens = $10, context_window = $11,
                 cost_usd = $12, ended_at = NOW()
             WHERE id = $1 AND status = 'running'",
        )
        .bind(id)
        .bind(status.as_str())
        .bind(error)
        .bind(meter.turns)
        .bind(meter.tool_calls)
        .bind(meter.input_tokens)
        .bind(meter.cache_read_tokens)
        .bind(meter.cache_write_tokens)
        .bind(meter.output_tokens)
        .bind(meter.context_tokens)
        .bind(meter.context_window)
        .bind(meter.cost_usd)
        .execute(&self.pool)
        .await
        .map_err(Error::query("end a run"))?;
        Ok(done.rows_affected() == 1)
    }

    async fn lose_runs(&self, unreported_secs: i64, error: &str) -> Result<Vec<UnitRun>> {
        let sql = format!(
            "UPDATE unit_runs SET status = 'failed', error = $2, activity = '', ended_at = NOW()
             WHERE status = 'running'
               AND reported_at < NOW() - make_interval(secs => $1::double precision)
             RETURNING {RUN_COLUMNS}"
        );
        let rows = sqlx::query(trusted(&sql))
            .bind(unreported_secs)
            .bind(error)
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("find lost runs"))?;
        rows.iter().map(run).collect()
    }

    async fn list_runs(&self, unit_id: &str) -> Result<Vec<UnitRun>> {
        let sql = format!(
            "SELECT {RUN_COLUMNS} FROM unit_runs WHERE unit_id = $1 ORDER BY arrival, started_at"
        );
        let rows = sqlx::query(trusted(&sql))
            .bind(unit_id)
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list runs"))?;
        rows.iter().map(run).collect()
    }
}
