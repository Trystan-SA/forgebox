use async_trait::async_trait;
use sqlx::postgres::PgRow;

use crate::diagnosis::{Diagnoses, Diagnosis, DiagnosisEnd, DiagnosisStatus};
use crate::error::{Error, Result};
use crate::rows::{get, opt_time, trusted};
use crate::store::PgStore;
use crate::unit_journal::Usage;

const COLUMNS: &str = "id, unit_id, provider, model, status, requested_by, summary, advice, error, \
    input_tokens, cache_read_tokens, cache_write_tokens, output_tokens, cost_usd, created_at, ended_at";

fn diagnosis(row: &PgRow) -> Result<Diagnosis> {
    const C: &str = "scan diagnosis";
    let advice = serde_json::from_str(&get::<String>(row, "advice", C)?)
        .map_err(|err| Error::data("diagnosis advice", err.to_string()))?;
    Ok(Diagnosis {
        id: get(row, "id", C)?,
        unit_id: get(row, "unit_id", C)?,
        provider: get(row, "provider", C)?,
        model: get(row, "model", C)?,
        status: DiagnosisStatus::parse(&get::<String>(row, "status", C)?)?,
        requested_by: get(row, "requested_by", C)?,
        summary: get(row, "summary", C)?,
        advice,
        error: get(row, "error", C)?,
        usage: Usage {
            input_tokens: get(row, "input_tokens", C)?,
            cache_read_tokens: get(row, "cache_read_tokens", C)?,
            cache_write_tokens: get(row, "cache_write_tokens", C)?,
            output_tokens: get(row, "output_tokens", C)?,
        },
        cost_usd: get(row, "cost_usd", C)?,
        created_at: get(row, "created_at", C)?,
        ended_at: opt_time(row, "ended_at", C)?,
    })
}

#[async_trait]
impl Diagnoses for PgStore {
    async fn open_diagnosis(&self, asked: &Diagnosis) -> Result<bool> {
        let opened = sqlx::query(
            "INSERT INTO diagnoses (id, unit_id, provider, model, status, requested_by, created_at)
             VALUES ($1, $2, $3, $4, 'running', $5, $6)
             ON CONFLICT (unit_id) WHERE status = 'running' DO NOTHING",
        )
        .bind(&asked.id)
        .bind(&asked.unit_id)
        .bind(&asked.provider)
        .bind(&asked.model)
        .bind(&asked.requested_by)
        .bind(asked.created_at)
        .execute(&self.pool)
        .await
        .map_err(Error::query("open diagnosis"))?;
        Ok(opened.rows_affected() == 1)
    }

    async fn claim_diagnosis(&self) -> Result<Option<Diagnosis>> {
        let sql = format!(
            "UPDATE diagnoses SET taken_at = now() WHERE id = (
                 SELECT id FROM diagnoses WHERE status = 'running' AND taken_at IS NULL
                 ORDER BY created_at, id LIMIT 1 FOR UPDATE SKIP LOCKED)
             RETURNING {COLUMNS}"
        );
        sqlx::query(trusted(&sql))
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("claim diagnosis"))?
            .as_ref()
            .map(diagnosis)
            .transpose()
    }

    async fn end_diagnosis(&self, id: &str, end: &DiagnosisEnd) -> Result<()> {
        let (status, summary, advice, error) = match &end.outcome {
            Ok(analysis) => (
                DiagnosisStatus::Succeeded,
                analysis.summary.as_str(),
                serde_json::to_string(&analysis.advice)
                    .map_err(|err| Error::data("diagnosis advice", err.to_string()))?,
                "",
            ),
            Err(error) => (DiagnosisStatus::Failed, "", "[]".to_owned(), error.as_str()),
        };
        sqlx::query(
            "UPDATE diagnoses SET status = $2, summary = $3, advice = $4, error = $5,
                 input_tokens = $6, cache_read_tokens = $7, cache_write_tokens = $8,
                 output_tokens = $9, cost_usd = $10, ended_at = now()
             WHERE id = $1 AND status = 'running'",
        )
        .bind(id)
        .bind(status.as_str())
        .bind(summary)
        .bind(advice)
        .bind(error)
        .bind(end.usage.input_tokens)
        .bind(end.usage.cache_read_tokens)
        .bind(end.usage.cache_write_tokens)
        .bind(end.usage.output_tokens)
        .bind(end.cost_usd)
        .execute(&self.pool)
        .await
        .map_err(Error::query("end diagnosis"))?;
        Ok(())
    }

    async fn lose_diagnoses(&self, taken_secs: i64, error: &str) -> Result<u64> {
        let lost = sqlx::query(
            "UPDATE diagnoses SET status = 'failed', error = $2, ended_at = now()
             WHERE status = 'running' AND taken_at <= now() - make_interval(secs => $1::float8)",
        )
        .bind(taken_secs)
        .bind(error)
        .execute(&self.pool)
        .await
        .map_err(Error::query("lose diagnoses"))?;
        Ok(lost.rows_affected())
    }

    async fn list_diagnoses(&self, unit_id: &str) -> Result<Vec<Diagnosis>> {
        let sql = format!(
            "SELECT {COLUMNS} FROM diagnoses WHERE unit_id = $1 ORDER BY created_at DESC, id DESC"
        );
        sqlx::query(trusted(&sql))
            .bind(unit_id)
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list diagnoses"))?
            .iter()
            .map(diagnosis)
            .collect()
    }
}
