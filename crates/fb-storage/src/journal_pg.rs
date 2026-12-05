//! PostgreSQL implementation of the queue, the journal and the approvals.
//!
//! Every statement is a single round trip except [`TaskQueue::interrupt_lost`],
//! which runs in one transaction. Time is the database's (`NOW()`), so
//! replicas with skewed clocks agree (specs 14.2.6).

use std::time::Duration;

use async_trait::async_trait;
use fb_sdk::{TaskRecord, TaskStatus};
use serde_json::Value;
use sqlx::{Row, postgres::PgRow};

use crate::error::{Error, Result};
use crate::journal::{
    ApprovalRecord, ApprovalStatus, ApprovalStore, CAUSE_WORKER_LOST, Finish, JournalStore,
    NewApproval, NewStep, StepRecord, StepStatus, StepType, TaskQueue,
};
use crate::rows::{get, text, trusted};
use crate::store::PgStore;

/// `WHERE` fragment (alias `t`) selecting claimable tasks: pending, or
/// interrupted with a worker-lost control step as the latest control step
/// (specs 15.4.5).
fn claimable() -> String {
    format!(
        "(t.status = 'pending' OR (t.status = 'interrupted' AND EXISTS (
            SELECT 1 FROM task_steps s
            WHERE s.task_id = t.id AND s.step_type = 'control'
              AND s.output->>'cause' = '{CAUSE_WORKER_LOST}'
              AND s.position = (SELECT MAX(c.position) FROM task_steps c
                                WHERE c.task_id = t.id AND c.step_type = 'control'))))"
    )
}

const CLAIM_RETURNING: &str =
    "RETURNING id, prompt, provider, model, user_id, session_id, created_at, started_at";

const CLAIM_SET: &str = "UPDATE tasks SET status = 'running', claimed_by = $1, claimed_at = NOW(),
        heartbeat_at = NOW(), started_at = COALESCE(started_at, NOW())";

fn claimed_task(row: &PgRow) -> Result<TaskRecord> {
    const C: &str = "scan claimed task";
    Ok(TaskRecord {
        id: get(row, "id", C)?,
        status: TaskStatus::Running,
        prompt: get(row, "prompt", C)?,
        provider: text(row, "provider", C)?,
        model: text(row, "model", C)?,
        user_id: text(row, "user_id", C)?,
        session_id: text(row, "session_id", C)?,
        created_at: get(row, "created_at", C)?,
        started_at: get(row, "started_at", C)?,
        ..TaskRecord::default()
    })
}

#[async_trait]
impl TaskQueue for PgStore {
    async fn claim_next(&self, worker_id: &str) -> Result<Option<TaskRecord>> {
        let sql = format!(
            "{CLAIM_SET}
             WHERE id = (SELECT t.id FROM tasks t WHERE {} ORDER BY t.created_at
                         LIMIT 1 FOR UPDATE OF t SKIP LOCKED)
             {CLAIM_RETURNING}",
            claimable()
        );
        let row = sqlx::query(trusted(&sql))
            .bind(worker_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("claim next task"))?;
        row.as_ref().map(claimed_task).transpose()
    }

    async fn claim(&self, task_id: &str, worker_id: &str) -> Result<Option<TaskRecord>> {
        let sql = format!(
            "{CLAIM_SET}
             WHERE id = (SELECT t.id FROM tasks t WHERE t.id = $2 AND {}
                         FOR UPDATE OF t SKIP LOCKED)
             {CLAIM_RETURNING}",
            claimable()
        );
        let row = sqlx::query(trusted(&sql))
            .bind(worker_id)
            .bind(task_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("claim task"))?;
        row.as_ref().map(claimed_task).transpose()
    }

    async fn heartbeat(&self, task_id: &str, worker_id: &str) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE tasks SET heartbeat_at = NOW()
             WHERE id = $1 AND claimed_by = $2 AND status = 'running'",
        )
        .bind(task_id)
        .bind(worker_id)
        .execute(&self.pool)
        .await
        .map_err(Error::query("task heartbeat"))?;
        Ok(done.rows_affected() > 0)
    }

    async fn finish(&self, task_id: &str, worker_id: &str, outcome: &Finish) -> Result<bool> {
        let terminal = outcome.status != TaskStatus::Interrupted;
        let done = sqlx::query(
            "UPDATE tasks SET status = $3, result = $4, error = $5,
                 completed_at = CASE WHEN $6 THEN NOW() ELSE NULL END,
                 cost = (SELECT COALESCE(SUM(cost), 0) FROM task_steps WHERE task_id = $1),
                 tokens_in = (SELECT COALESCE(SUM(tokens_in), 0)::INTEGER FROM task_steps WHERE task_id = $1),
                 tokens_out = (SELECT COALESCE(SUM(tokens_out), 0)::INTEGER FROM task_steps WHERE task_id = $1)
             WHERE id = $1 AND claimed_by = $2 AND status = 'running'",
        )
        .bind(task_id)
        .bind(worker_id)
        .bind(outcome.status.as_str())
        .bind(&outcome.result)
        .bind(&outcome.error)
        .bind(terminal)
        .execute(&self.pool)
        .await
        .map_err(Error::query("finish task"))?;
        Ok(done.rows_affected() > 0)
    }

    async fn interrupt_lost(
        &self,
        stale_after: Duration,
        detector: &str,
        control: &Value,
    ) -> Result<Vec<String>> {
        const C: &str = "interrupt lost tasks";
        let control = serde_json::to_string(control).map_err(Error::json("encode control step"))?;
        let mut tx = self.pool.begin().await.map_err(Error::query(C))?;
        let lost: Vec<String> = sqlx::query_scalar(
            "UPDATE tasks SET status = 'interrupted'
             WHERE status = 'running'
               AND heartbeat_at < NOW() - make_interval(secs => $1::double precision)
             RETURNING id",
        )
        .bind(stale_after.as_secs_f64())
        .fetch_all(&mut *tx)
        .await
        .map_err(Error::query(C))?;
        for task_id in &lost {
            sqlx::query(
                "INSERT INTO task_steps
                     (task_id, position, step_type, status, triggered_by, worker_id,
                      started_at, ended_at, input, output)
                 VALUES ($1,
                         (SELECT COALESCE(MAX(position), 0) + 1 FROM task_steps WHERE task_id = $1),
                         'control', 'finished', $2, $3, NOW(), NOW(), '{}'::jsonb, $4::jsonb)",
            )
            .bind(task_id)
            .bind(format!("worker:{detector}"))
            .bind(detector)
            .bind(&control)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        }
        tx.commit().await.map_err(Error::query(C))?;
        Ok(lost)
    }
}

fn step_row(row: &PgRow) -> Result<StepRecord> {
    const C: &str = "scan step";
    let input: String = get(row, "input", C)?;
    let output: Option<String> = get(row, "output", C)?;
    Ok(StepRecord {
        position: get(row, "position", C)?,
        step: NewStep {
            task_id: get(row, "task_id", C)?,
            step_type: StepType::parse(&get::<String>(row, "step_type", C)?)?,
            status: StepStatus::parse(&get::<String>(row, "status", C)?)?,
            parent_position: get(row, "parent_position", C)?,
            started_position: get(row, "started_position", C)?,
            triggered_by: get(row, "triggered_by", C)?,
            worker_id: get(row, "worker_id", C)?,
            started_at: get(row, "started_at", C)?,
            ended_at: get(row, "ended_at", C)?,
            input: serde_json::from_str(&input).map_err(Error::json("decode step input"))?,
            output: output
                .map(|raw| serde_json::from_str(&raw))
                .transpose()
                .map_err(Error::json("decode step output"))?,
            tokens_in: get(row, "tokens_in", C)?,
            tokens_out: get(row, "tokens_out", C)?,
            cost: get(row, "cost", C)?,
        },
    })
}

#[async_trait]
impl JournalStore for PgStore {
    async fn append_step(&self, step: &NewStep) -> Result<i64> {
        let input = serde_json::to_string(&step.input).map_err(Error::json("encode step input"))?;
        let output = step
            .output
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(Error::json("encode step output"))?;
        // The position and the claim check are evaluated by the same
        // statement: a worker that lost its claim inserts nothing, and two
        // writers racing for a position collide on the primary key.
        let position: Option<i64> = sqlx::query_scalar(
            "INSERT INTO task_steps
                 (task_id, position, step_type, status, parent_position, started_position,
                  triggered_by, worker_id, started_at, ended_at, input, output,
                  tokens_in, tokens_out, cost)
             SELECT t.id,
                    (SELECT COALESCE(MAX(position), 0) + 1 FROM task_steps WHERE task_id = t.id),
                    $2, $3, $4, $5, $6, $7, $8, $9, $10::jsonb, $11::jsonb, $12, $13, $14
             FROM tasks t
             WHERE t.id = $1 AND t.claimed_by = $7 AND t.status = 'running'
             FOR SHARE OF t
             RETURNING position",
        )
        .bind(&step.task_id)
        .bind(step.step_type.as_str())
        .bind(step.status.as_str())
        .bind(step.parent_position)
        .bind(step.started_position)
        .bind(&step.triggered_by)
        .bind(&step.worker_id)
        .bind(step.started_at)
        .bind(step.ended_at)
        .bind(input)
        .bind(output)
        .bind(step.tokens_in)
        .bind(step.tokens_out)
        .bind(step.cost)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("append step"))?;
        position.ok_or_else(|| Error::NotClaimed {
            task_id: step.task_id.clone(),
            worker_id: step.worker_id.clone(),
        })
    }

    async fn list_steps(&self, task_id: &str) -> Result<Vec<StepRecord>> {
        let rows = sqlx::query(
            "SELECT task_id, position, step_type, status, parent_position, started_position,
                    triggered_by, worker_id, started_at, ended_at,
                    input::text AS input, output::text AS output,
                    tokens_in, tokens_out, cost
             FROM task_steps WHERE task_id = $1 ORDER BY position",
        )
        .bind(task_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query("list steps"))?;
        rows.iter().map(step_row).collect()
    }
}

#[async_trait]
impl ApprovalStore for PgStore {
    async fn create_approval(&self, approval: &NewApproval) -> Result<()> {
        sqlx::query(
            "INSERT INTO task_approvals (id, task_id, tool_call_id, tool) VALUES ($1, $2, $3, $4)",
        )
        .bind(&approval.id)
        .bind(&approval.task_id)
        .bind(&approval.tool_call_id)
        .bind(&approval.tool)
        .execute(&self.pool)
        .await
        .map_err(Error::query("create approval"))?;
        Ok(())
    }

    async fn resolve_approval(&self, id: &str, approved: bool, resolved_by: &str) -> Result<bool> {
        let status = if approved {
            ApprovalStatus::Approved
        } else {
            ApprovalStatus::Denied
        };
        let done = sqlx::query(
            "UPDATE task_approvals SET status = $2, resolved_at = NOW(), resolved_by = $3
             WHERE id = $1 AND status = 'pending'",
        )
        .bind(id)
        .bind(status.as_str())
        .bind(resolved_by)
        .execute(&self.pool)
        .await
        .map_err(Error::query("resolve approval"))?;
        Ok(done.rows_affected() > 0)
    }

    async fn cancel_approval(&self, id: &str) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE task_approvals SET status = 'canceled', resolved_at = NOW()
             WHERE id = $1 AND status = 'pending'",
        )
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(Error::query("cancel approval"))?;
        Ok(done.rows_affected() > 0)
    }

    async fn get_approval(&self, id: &str) -> Result<Option<ApprovalRecord>> {
        const C: &str = "get approval";
        let row = sqlx::query("SELECT status, resolved_by FROM task_approvals WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query(C))?;
        row.map(|row| {
            let resolved_by: Option<String> =
                row.try_get("resolved_by").map_err(Error::query(C))?;
            Ok(ApprovalRecord {
                status: ApprovalStatus::parse(&get::<String>(&row, "status", C)?)?,
                resolved_by,
            })
        })
        .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claimable_predicate_names_the_worker_lost_cause() {
        let sql = claimable();
        assert!(sql.contains("t.status = 'pending'"));
        assert!(sql.contains("'interrupted'"));
        assert!(sql.contains("'worker_lost'"));
    }

    #[test]
    fn claim_statements_use_the_alias_the_predicate_expects() {
        // Both claim statements select from `tasks t`; the predicate refers
        // to `t`, so the alias must be present next to it.
        assert!(claimable().contains("t.id"));
    }
}
