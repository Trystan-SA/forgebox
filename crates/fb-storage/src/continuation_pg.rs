use chrono::{DateTime, Utc};
use sqlx::Row;

use crate::delivery::delivering_exit;
use crate::error::{Error, Result};
use crate::links::{chain_order, follows};
use crate::store::PgStore;
use crate::unit_run::{LineAnswer, RunStatus};
use crate::unit_run_pg::{chain_text, stored_chain};
use crate::work::{FactoryStore, Place, UnitState, UnitStore};

pub(crate) struct Continuation {
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) exit_id: String,
    pub(crate) changes: String,
    pub(crate) chain: String,
}

struct Latest {
    line_id: String,
    line_name: String,
    exit_id: String,
    status: String,
    started_at: DateTime<Utc>,
    given_chain: String,
    left_changes: Option<String>,
    left_chain: Option<String>,
}

impl PgStore {
    pub(crate) async fn continuation(&self, unit_id: &str) -> Result<Option<Continuation>> {
        let Some(unit) = self.get_unit(unit_id).await? else {
            return Ok(None);
        };
        if unit.place != Place::Factory || unit.state != Some(UnitState::Waiting) {
            return Ok(None);
        }
        let Some(run) = self.latest_run(unit_id).await? else {
            return Ok(None);
        };
        if run.status != RunStatus::Succeeded.as_str()
            || run.line_id != unit.line_id
            || !run.exit_id.is_empty()
        {
            return Ok(None);
        }
        let Some(factory) = self.get_factory(&unit.factory_id).await? else {
            return Ok(None);
        };
        let left = run.left_chain.is_some();
        let mut chain = stored_chain(run.left_chain.as_deref().unwrap_or(&run.given_chain))?;
        if chain.origin.is_empty() {
            chain.origin.clone_from(&run.line_id);
        }
        let next = follows(&factory.lines, &chain.origin, &run.line_id);
        let last = chain_order(&factory.lines, &chain.origin).last() == Some(&run.line_id.as_str());
        let exit = delivering_exit(&factory.exits, &factory.lines, &chain.origin)
            .filter(|exit| last && exit.runs());
        let (to, exit_id) = match (next, exit) {
            (Some(line), _) => (line.to_owned(), String::new()),
            (None, Some(exit)) => (run.line_id.clone(), exit.id.clone()),
            (None, None) => return Ok(None),
        };
        if !left {
            chain.answers.retain(|kept| kept.line_id != run.line_id);
            chain.answers.push(LineAnswer {
                line_id: run.line_id.clone(),
                line_name: run.line_name.clone(),
                text: self.journaled_answer(unit_id, &run).await?,
            });
        }
        let changes = match run.left_changes {
            Some(changes) => changes,
            None => self.journaled_changes(unit_id, &run).await?,
        };
        Ok(Some(Continuation {
            to,
            exit_id,
            chain: chain_text(&chain.origin, &chain.answers)?,
            from: run.line_id,
            changes,
        }))
    }

    async fn latest_run(&self, unit_id: &str) -> Result<Option<Latest>> {
        const C: &str = "read the latest run";
        let row = sqlx::query(
            "SELECT line_id, line_name, exit_id, status, started_at, given_chain, left_changes, left_chain
             FROM unit_runs WHERE unit_id = $1 ORDER BY started_at DESC LIMIT 1",
        )
        .bind(unit_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query(C))?;
        row.map(|row| {
            Ok(Latest {
                line_id: row.try_get("line_id").map_err(Error::query(C))?,
                line_name: row.try_get("line_name").map_err(Error::query(C))?,
                exit_id: row.try_get("exit_id").map_err(Error::query(C))?,
                status: row.try_get("status").map_err(Error::query(C))?,
                started_at: row.try_get("started_at").map_err(Error::query(C))?,
                given_chain: row.try_get("given_chain").map_err(Error::query(C))?,
                left_changes: row.try_get("left_changes").map_err(Error::query(C))?,
                left_chain: row.try_get("left_chain").map_err(Error::query(C))?,
            })
        })
        .transpose()
    }

    async fn journaled_answer(&self, unit_id: &str, run: &Latest) -> Result<String> {
        let text: Option<String> = sqlx::query_scalar(
            "SELECT text FROM unit_journal
             WHERE unit_id = $1 AND line_id = $2 AND at >= $3 AND kind = 'output'
               AND text NOT LIKE 'Changes in the working copy:%'
             ORDER BY seq DESC LIMIT 1",
        )
        .bind(unit_id)
        .bind(&run.line_id)
        .bind(run.started_at)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("read the answer of a run"))?;
        Ok(text.unwrap_or_default())
    }

    async fn journaled_changes(&self, unit_id: &str, run: &Latest) -> Result<String> {
        let text: Option<String> = sqlx::query_scalar(
            "SELECT replace(encode(convert_to(
                        CASE WHEN kind = 'output' THEN substr(text, strpos(text, E'\\n') + 1)
                             WHEN text = '(no output)' THEN ''
                             ELSE text END, 'UTF8'), 'base64'), E'\\n', '')
             FROM unit_journal
             WHERE unit_id = $1 AND line_id = $2 AND at >= $3
               AND (kind = 'changes'
                    OR (kind = 'output' AND text LIKE 'Changes in the working copy:%'))
             ORDER BY seq DESC LIMIT 1",
        )
        .bind(unit_id)
        .bind(&run.line_id)
        .bind(run.started_at)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("read the changes of a run"))?;
        Ok(text.unwrap_or_default())
    }
}
