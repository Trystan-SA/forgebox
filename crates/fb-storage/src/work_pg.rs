use std::collections::HashMap;

use async_trait::async_trait;
use sqlx::postgres::PgRow;
use uuid::Uuid;

use crate::error::{Error, Result};
use crate::form::Form;
use crate::links::check_links;
use crate::router::Router;
use crate::rows::{get, text, trusted};
use crate::skill::Ref as SkillRef;
use crate::store::PgStore;
use crate::unit_journal::{Kind as RecordKind, Record};
use crate::work::{
    Direction, Edit, Entry, EntryKind, Exit, ExitKind, Factory, FactoryStore, Handoff, Harness,
    Line, LineKind, Move, Place, Point, Removal, Revision, Unit, UnitFilter, UnitState, UnitStore,
    check_feeds,
};
use chrono::{DateTime, Utc};

pub(crate) const UNIT_COLUMNS: &str = "id, project_id, title, request, branch, place, holder, factory_id, \
     line_id, node_id, state, reason, created_by, created_at, updated_at";

const HANDOFF_COLUMNS: &str =
    "id, unit_id, direction, user_id, at, factory_id, line_id, node_id, state, reason";

pub(crate) const JOURNAL_COLUMNS: &str = "id, unit_id, at, kind, actor, factory_id, line_id, node_id, \
     from_line_id, from_state, to_state, text";

const FACTORY_COLUMNS: &str = "id, project_id, name, created_by, created_at, updated_at";

pub(crate) fn unit(row: &PgRow) -> Result<Unit> {
    const C: &str = "scan unit of work";
    Ok(Unit {
        id: get(row, "id", C)?,
        project_id: get(row, "project_id", C)?,
        title: get(row, "title", C)?,
        request: get(row, "request", C)?,
        branch: get(row, "branch", C)?,
        place: Place::parse(&get::<String>(row, "place", C)?)?,
        holder: get(row, "holder", C)?,
        factory_id: text(row, "factory_id", C)?,
        line_id: text(row, "line_id", C)?,
        node_id: get(row, "node_id", C)?,
        state: UnitState::parse_stored(&get::<String>(row, "state", C)?)?,
        reason: get(row, "reason", C)?,
        created_by: get(row, "created_by", C)?,
        created_at: get(row, "created_at", C)?,
        updated_at: get(row, "updated_at", C)?,
    })
}

fn handoff(row: &PgRow) -> Result<Handoff> {
    const C: &str = "scan handoff";
    Ok(Handoff {
        id: get(row, "id", C)?,
        unit_id: get(row, "unit_id", C)?,
        direction: Direction::parse(&get::<String>(row, "direction", C)?)?,
        user_id: get(row, "user_id", C)?,
        at: get(row, "at", C)?,
        factory_id: get(row, "factory_id", C)?,
        line_id: get(row, "line_id", C)?,
        node_id: get(row, "node_id", C)?,
        state: UnitState::parse_stored(&get::<String>(row, "state", C)?)?,
        reason: get(row, "reason", C)?,
    })
}

fn factory(
    row: &PgRow,
    entries: Vec<Entry>,
    exits: Vec<Exit>,
    lines: Vec<Line>,
) -> Result<Factory> {
    const C: &str = "scan factory";
    Ok(Factory {
        id: get(row, "id", C)?,
        project_id: get(row, "project_id", C)?,
        name: get(row, "name", C)?,
        entries,
        exits,
        lines,
        created_by: get(row, "created_by", C)?,
        created_at: get(row, "created_at", C)?,
        updated_at: get(row, "updated_at", C)?,
    })
}

async fn insert_entries(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    factory_id: &str,
    entries: &[Entry],
    context: &'static str,
) -> Result<()> {
    for (position, entry) in (0_i32..).zip(entries) {
        sqlx::query(
            "INSERT INTO factory_entries (id, factory_id, kind, name, position, line_id, form, detached, x, y)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(&entry.id)
        .bind(factory_id)
        .bind(entry.kind.as_str())
        .bind(&entry.name)
        .bind(position)
        .bind(&entry.line_id)
        .bind(form_text(entry)?)
        .bind(entry.detached)
        .bind(entry.at.map(|p| p.x))
        .bind(entry.at.map(|p| p.y))
        .execute(&mut **tx)
        .await
        .map_err(Error::query(context))?;
    }
    Ok(())
}

async fn insert_exits(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    factory_id: &str,
    exits: &[Exit],
    context: &'static str,
) -> Result<()> {
    for (position, exit) in (0_i32..).zip(exits) {
        sqlx::query(
            "INSERT INTO factory_exits (id, factory_id, kind, name, position, line_ids, harness, model, detached, x, y, body)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(&exit.id)
        .bind(factory_id)
        .bind(exit.kind.as_str())
        .bind(&exit.name)
        .bind(position)
        .bind(line_ids_text(exit)?)
        .bind(exit.harness.map_or("", Harness::as_str))
        .bind(&exit.model)
        .bind(exit.detached)
        .bind(exit.at.map(|p| p.x))
        .bind(exit.at.map(|p| p.y))
        .bind(&exit.body)
        .execute(&mut **tx)
        .await
        .map_err(Error::query(context))?;
    }
    Ok(())
}

pub(crate) async fn insert_unit(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    unit: &Unit,
) -> Result<()> {
    let sql = format!(
        "INSERT INTO units_of_work ({UNIT_COLUMNS})
         VALUES ($1, $2, $3, $4, $5, $6, $7, NULLIF($8, ''), NULLIF($9, ''), $10, $11, $12,
                 $13, $14, $15)"
    );
    sqlx::query(trusted(&sql))
        .bind(&unit.id)
        .bind(&unit.project_id)
        .bind(&unit.title)
        .bind(&unit.request)
        .bind(&unit.branch)
        .bind(unit.place.as_str())
        .bind(&unit.holder)
        .bind(&unit.factory_id)
        .bind(&unit.line_id)
        .bind(&unit.node_id)
        .bind(unit.state.map_or("", UnitState::as_str))
        .bind(&unit.reason)
        .bind(&unit.created_by)
        .bind(unit.created_at)
        .bind(unit.updated_at)
        .execute(&mut **tx)
        .await
        .map_err(Error::query("create unit of work"))?;
    Ok(())
}

pub(crate) async fn insert_record(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    record: &Record,
) -> Result<()> {
    let sql = format!(
        "INSERT INTO unit_journal ({JOURNAL_COLUMNS})
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)"
    );
    sqlx::query(trusted(&sql))
        .bind(&record.id)
        .bind(&record.unit_id)
        .bind(record.at)
        .bind(record.kind.as_str())
        .bind(&record.actor)
        .bind(&record.factory_id)
        .bind(&record.line_id)
        .bind(&record.node_id)
        .bind(&record.from_line_id)
        .bind(record.from_state.map_or("", UnitState::as_str))
        .bind(record.to_state.map_or("", UnitState::as_str))
        .bind(&record.text)
        .execute(&mut **tx)
        .await
        .map_err(Error::query("write journal record"))?;
    Ok(())
}

impl PgStore {
    pub(crate) async fn settle(&self, id: &str, moved: Option<PgRow>) -> Result<Move> {
        if let Some(row) = moved {
            return unit(&row).map(Move::Moved);
        }
        Ok(match self.get_unit(id).await? {
            Some(current) => Move::Refused(current),
            None => Move::Missing,
        })
    }

    async fn entries_of(&self, factory_id: Option<&str>) -> Result<HashMap<String, Vec<Entry>>> {
        const C: &str = "list factory entries";
        let rows = sqlx::query(
            "SELECT id, factory_id, kind, name, line_id, form, detached, x, y FROM factory_entries
             WHERE $1 = '' OR factory_id = $1
             ORDER BY factory_id, position",
        )
        .bind(factory_id.unwrap_or_default())
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query(C))?;
        let mut entries: HashMap<String, Vec<Entry>> = HashMap::new();
        for row in &rows {
            let kind: String = get(row, "kind", C)?;
            entries
                .entry(get(row, "factory_id", C)?)
                .or_default()
                .push(Entry {
                    id: get(row, "id", C)?,
                    kind: EntryKind::parse(&kind).map_err(|err| Error::data(C, err.to_string()))?,
                    name: get(row, "name", C)?,
                    line_id: get(row, "line_id", C)?,
                    detached: get(row, "detached", C)?,
                    form: form_of(row, C)?,
                    at: point(row, C)?,
                });
        }
        Ok(entries)
    }

    async fn exits_of(&self, factory_id: Option<&str>) -> Result<HashMap<String, Vec<Exit>>> {
        const C: &str = "list factory exits";
        let rows = sqlx::query(
            "SELECT id, factory_id, kind, name, line_ids, harness, model, detached, x, y, body FROM factory_exits
             WHERE $1 = '' OR factory_id = $1
             ORDER BY factory_id, position",
        )
        .bind(factory_id.unwrap_or_default())
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query(C))?;
        let mut exits: HashMap<String, Vec<Exit>> = HashMap::new();
        for row in &rows {
            let kind: String = get(row, "kind", C)?;
            let kind = ExitKind::parse(&kind).map_err(|err| Error::data(C, err.to_string()))?;
            exits
                .entry(get(row, "factory_id", C)?)
                .or_default()
                .push(Exit {
                    id: get(row, "id", C)?,
                    kind,
                    name: get(row, "name", C)?,
                    line_ids: line_ids_of(row, C)?,
                    harness: harness_of(row, C)?
                        .or((kind == ExitKind::PullRequest).then_some(Harness::ClaudeCode)),
                    model: get(row, "model", C)?,
                    body: get(row, "body", C)?,
                    detached: get(row, "detached", C)?,
                    at: point(row, C)?,
                });
        }
        Ok(exits)
    }

    async fn lines_of(&self, factory_id: Option<&str>) -> Result<HashMap<String, Vec<Line>>> {
        const C: &str = "list factory lines";
        let rows = sqlx::query(
            "SELECT l.factory_id, l.automation_id, l.kind, l.body, l.harness, l.model, l.router, l.next, l.x, l.y,
                    COALESCE(NULLIF(l.name, ''), a.name, '') AS name
             FROM factory_lines l LEFT JOIN automations a ON a.id = l.automation_id
             WHERE $1 = '' OR l.factory_id = $1
             ORDER BY l.factory_id, l.position",
        )
        .bind(factory_id.unwrap_or_default())
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query(C))?;
        let attached = sqlx::query(
            "SELECT ls.factory_id, ls.automation_id, s.id, s.name, s.description
             FROM factory_line_skills ls JOIN skills s ON s.id = ls.skill_id
             WHERE $1 = '' OR ls.factory_id = $1
             ORDER BY ls.factory_id, ls.automation_id, ls.position",
        )
        .bind(factory_id.unwrap_or_default())
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query(C))?;
        let mut skills: HashMap<(String, String), Vec<SkillRef>> = HashMap::new();
        for row in &attached {
            skills
                .entry((get(row, "factory_id", C)?, get(row, "automation_id", C)?))
                .or_default()
                .push(SkillRef {
                    id: get(row, "id", C)?,
                    name: get(row, "name", C)?,
                    description: get(row, "description", C)?,
                });
        }
        let mut lines: HashMap<String, Vec<Line>> = HashMap::new();
        for row in &rows {
            let factory_id: String = get(row, "factory_id", C)?;
            let automation_id: String = get(row, "automation_id", C)?;
            let line_skills = skills
                .remove(&(factory_id.clone(), automation_id.clone()))
                .unwrap_or_default();
            let kind: String = get(row, "kind", C)?;
            lines.entry(factory_id).or_default().push(Line {
                automation_id,
                name: get(row, "name", C)?,
                kind: LineKind::parse(&kind).map_err(|err| Error::data(C, err.to_string()))?,
                body: get(row, "body", C)?,
                harness: harness_of(row, C)?,
                model: get(row, "model", C)?,
                router: router_of(row, C)?,
                at: point(row, C)?,
                next: next_of(row, C)?,
                skills: line_skills,
            });
        }
        Ok(lines)
    }
}

#[async_trait]
impl UnitStore for PgStore {
    async fn create_unit(&self, unit: &Unit) -> Result<()> {
        const C: &str = "create unit of work";
        let mut tx = self.pool.begin().await.map_err(Error::query(C))?;
        insert_unit(&mut tx, unit).await?;
        insert_record(
            &mut tx,
            &Record::about(unit, RecordKind::Opened, &unit.created_by, &unit.request),
        )
        .await?;
        tx.commit().await.map_err(Error::query(C))
    }

    async fn get_unit(&self, id: &str) -> Result<Option<Unit>> {
        let sql = format!("SELECT {UNIT_COLUMNS} FROM units_of_work WHERE id = $1");
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("get unit of work"))?;
        row.as_ref().map(unit).transpose()
    }

    async fn list_units(&self, filter: &UnitFilter) -> Result<Vec<Unit>> {
        let sql = format!(
            "SELECT {UNIT_COLUMNS} FROM units_of_work
             WHERE ((place = 'workbench' AND holder = $1) OR place = 'factory')
               AND ($2 = '' OR place = $2)
               AND ($3 = '' OR (place = 'factory' AND factory_id = $3))
               AND ($4 = '' OR project_id = $4)
               AND ($5 = '' OR title ILIKE $5 ESCAPE '\\' OR request ILIKE $5 ESCAPE '\\')
               AND ($6 = '' OR state = $6)
               AND ($7::timestamptz IS NULL OR created_at >= $7)
             ORDER BY (CASE WHEN $8 THEN created_at END) DESC,
                      (CASE WHEN $8 THEN id END) DESC,
                      created_at, id
             LIMIT $9 OFFSET $10"
        );
        let search = &filter.search;
        let rows = sqlx::query(trusted(&sql))
            .bind(&filter.holder)
            .bind(filter.place.map_or("", Place::as_str))
            .bind(filter.factory_id.as_deref().unwrap_or_default())
            .bind(filter.project_id.as_deref().unwrap_or_default())
            .bind(search.like_pattern())
            .bind(search.state.map_or("", UnitState::as_str))
            .bind(search.since)
            .bind(search.newest_first)
            .bind(search.limit)
            .bind(search.offset.max(0))
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list units of work"))?;
        rows.iter().map(unit).collect()
    }

    async fn edit_unit(&self, id: &str, holder: &str, edit: &Edit) -> Result<Move> {
        let sql = format!(
            "UPDATE units_of_work
             SET title = COALESCE($3, title), request = COALESCE($4, request),
                 branch = COALESCE($5, branch), updated_at = NOW()
             WHERE id = $1 AND place = 'workbench' AND holder = $2
             RETURNING {UNIT_COLUMNS}"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(holder)
            .bind(edit.title.as_deref())
            .bind(edit.request.as_deref())
            .bind(edit.branch.as_deref())
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("edit unit of work"))?;
        self.settle(id, row).await
    }

    async fn take_unit(&self, id: &str, user_id: &str) -> Result<Move> {
        let sql = format!(
            "WITH prev AS (
                 SELECT id AS unit_id, COALESCE(factory_id, '') AS was_factory,
                        COALESCE(line_id, '') AS was_line, node_id AS was_node,
                        state AS was_state, reason AS was_reason
                 FROM units_of_work
                 WHERE id = $1 AND place = 'factory'
                   AND state IN ('stalled', 'rejected', 'waiting')
                 FOR UPDATE
             ), moved AS (
                 UPDATE units_of_work
                 SET place = 'workbench', holder = $2, factory_id = NULL, line_id = NULL,
                     node_id = '', state = '', updated_at = NOW()
                 WHERE id IN (SELECT unit_id FROM prev)
                 RETURNING {UNIT_COLUMNS}
             ), logged AS (
                 INSERT INTO unit_handoffs ({HANDOFF_COLUMNS})
                 SELECT $3, unit_id, 'take', $2, NOW(), was_factory, was_line, was_node,
                        was_state, was_reason
                 FROM prev
             ), journal AS (
                 INSERT INTO unit_journal ({JOURNAL_COLUMNS})
                 SELECT $4, unit_id, NOW(), 'taken', $2, was_factory, was_line, was_node, '',
                        was_state, '', was_reason
                 FROM prev
             ), ended AS (
                 UPDATE workbench_sessions
                 SET state = 'stopped', step = '', ended_at = NOW(), updated_at = NOW()
                 WHERE unit_id IN (SELECT id FROM moved)
                   AND state NOT IN ('failed', 'stopped')
             )
             SELECT {UNIT_COLUMNS} FROM moved"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(user_id)
            .bind(Uuid::new_v4().to_string())
            .bind(Uuid::new_v4().to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("take unit of work"))?;
        self.settle(id, row).await
    }

    async fn relaunch_unit(&self, id: &str, user_id: &str) -> Result<Move> {
        let sql = format!(
            "WITH prev AS (
                 SELECT id AS unit_id, reason AS was_reason
                 FROM units_of_work
                 WHERE id = $1 AND place = 'factory' AND state = 'stalled'
                 FOR UPDATE
             ), moved AS (
                 UPDATE units_of_work
                 SET state = 'in_progress', reason = '', updated_at = NOW()
                 WHERE id IN (SELECT unit_id FROM prev)
                 RETURNING {UNIT_COLUMNS}
             ), journal AS (
                 INSERT INTO unit_journal ({JOURNAL_COLUMNS})
                 SELECT $3, id, NOW(), 'state', $2, factory_id, line_id, node_id, '',
                        'stalled', state, ''
                 FROM moved
             )
             SELECT {UNIT_COLUMNS} FROM moved"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(user_id)
            .bind(Uuid::new_v4().to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("relaunch unit of work"))?;
        self.settle(id, row).await
    }

    async fn cancel_unit(&self, id: &str, user_id: &str) -> Result<Move> {
        let sql = format!(
            "WITH prev AS (
                 SELECT id AS unit_id, reason AS was_reason
                 FROM units_of_work
                 WHERE id = $1 AND place = 'factory' AND state = 'in_progress'
                 FOR UPDATE
             ), moved AS (
                 UPDATE units_of_work
                 SET state = 'stalled', reason = 'Cancelled', updated_at = NOW()
                 WHERE id IN (SELECT unit_id FROM prev)
                 RETURNING {UNIT_COLUMNS}
             ), journal AS (
                 INSERT INTO unit_journal ({JOURNAL_COLUMNS})
                 SELECT $3, id, NOW(), 'state', $2, factory_id, line_id, node_id, '',
                        'in_progress', state, reason
                 FROM moved
             )
             SELECT {UNIT_COLUMNS} FROM moved"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(user_id)
            .bind(Uuid::new_v4().to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("cancel unit of work"))?;
        self.settle(id, row).await
    }

    async fn send_unit(
        &self,
        id: &str,
        user_id: &str,
        factory_id: &str,
        line_id: &str,
    ) -> Result<Move> {
        let sql = format!(
            "WITH moved AS (
                 UPDATE units_of_work
                 SET place = 'factory', holder = '', factory_id = $3, line_id = $4,
                     node_id = '', state = 'in_progress', reason = '', updated_at = NOW()
                 WHERE id = $1 AND place = 'workbench' AND holder = $2
                   AND EXISTS (SELECT 1 FROM factory_lines l
                               JOIN factories f ON f.id = l.factory_id
                               WHERE l.factory_id = $3 AND l.automation_id = $4
                                 AND f.project_id = units_of_work.project_id)
                 RETURNING {UNIT_COLUMNS}
             ), logged AS (
                 INSERT INTO unit_handoffs ({HANDOFF_COLUMNS})
                 SELECT $5, id, 'send', $2, NOW(), factory_id, line_id, node_id, state, reason
                 FROM moved
             ), journal AS (
                 INSERT INTO unit_journal ({JOURNAL_COLUMNS})
                 SELECT $6, id, NOW(), 'sent', $2, factory_id, line_id, node_id, '', '', state, ''
                 FROM moved
             ), ended AS (
                 UPDATE workbench_sessions
                 SET state = 'stopped', step = '', ended_at = NOW(), updated_at = NOW()
                 WHERE unit_id IN (SELECT id FROM moved)
                   AND state NOT IN ('failed', 'stopped')
             )
             SELECT {UNIT_COLUMNS} FROM moved"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(user_id)
            .bind(factory_id)
            .bind(line_id)
            .bind(Uuid::new_v4().to_string())
            .bind(Uuid::new_v4().to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("send unit of work"))?;
        self.settle(id, row).await
    }

    async fn replay_unit(&self, id: &str, user_id: &str, run_id: &str) -> Result<Move> {
        let sql = format!(
            "WITH source AS (
                 SELECT factory_id AS to_factory, line_id AS to_line, exit_id AS to_exit
                 FROM unit_runs WHERE id = $3 AND unit_id = $1
             ), prev AS (
                 SELECT u.id AS unit_id, u.place AS was_place, s.to_factory, s.to_line, s.to_exit
                 FROM units_of_work u CROSS JOIN source s
                 WHERE u.id = $1
                   AND ((u.place = 'workbench' AND u.holder = $2)
                        OR (u.place = 'factory' AND u.state <> 'in_progress'))
                   AND EXISTS (SELECT 1 FROM factory_lines l
                               JOIN factories f ON f.id = l.factory_id
                               WHERE l.factory_id = s.to_factory AND l.automation_id = s.to_line
                                 AND f.project_id = u.project_id)
                   AND (s.to_exit = '' OR EXISTS (SELECT 1 FROM factory_exits x
                        WHERE x.factory_id = s.to_factory AND x.id = s.to_exit))
                 FOR UPDATE OF u
             ), moved AS (
                 UPDATE units_of_work
                 SET place = 'factory', holder = '',
                     factory_id = (SELECT to_factory FROM prev),
                     line_id = (SELECT to_line FROM prev),
                     node_id = (SELECT to_exit FROM prev), state = 'in_progress', reason = '',
                     updated_at = NOW()
                 WHERE id IN (SELECT unit_id FROM prev)
                 RETURNING {UNIT_COLUMNS}
             ), logged AS (
                 INSERT INTO unit_handoffs ({HANDOFF_COLUMNS})
                 SELECT $4, moved.id, 'send', $2, NOW(), moved.factory_id, moved.line_id,
                        moved.node_id, moved.state, moved.reason
                 FROM moved JOIN prev ON prev.unit_id = moved.id
                 WHERE prev.was_place = 'workbench'
             ), journal AS (
                 INSERT INTO unit_journal ({JOURNAL_COLUMNS})
                 SELECT $5, id, NOW(), 'sent', $2, factory_id, line_id, node_id, '', '', state, ''
                 FROM moved
             ), replayed AS (
                 INSERT INTO unit_replays (record_id, run_id)
                 SELECT $5, $3 FROM moved
             ), ended AS (
                 UPDATE workbench_sessions
                 SET state = 'stopped', step = '', ended_at = NOW(), updated_at = NOW()
                 WHERE unit_id IN (SELECT id FROM moved)
                   AND state NOT IN ('failed', 'stopped')
             )
             SELECT {UNIT_COLUMNS} FROM moved"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(user_id)
            .bind(run_id)
            .bind(Uuid::new_v4().to_string())
            .bind(Uuid::new_v4().to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("replay a run"))?;
        self.settle(id, row).await
    }

    async fn continue_unit(&self, id: &str, user_id: &str) -> Result<Move> {
        let Some(found) = self.continuation(id).await? else {
            return self.settle(id, None).await;
        };
        let sql = format!(
            "WITH prev AS (
                 SELECT u.id AS unit_id FROM units_of_work u
                 WHERE u.id = $1 AND u.place = 'factory' AND u.state = 'waiting' AND u.line_id = $3
                 FOR UPDATE OF u
             ), moved AS (
                 UPDATE units_of_work
                 SET line_id = $4, node_id = $8, state = 'in_progress', reason = '',
                     updated_at = NOW()
                 WHERE id IN (SELECT unit_id FROM prev)
                 RETURNING {UNIT_COLUMNS}
             ), journal AS (
                 INSERT INTO unit_journal ({JOURNAL_COLUMNS})
                 SELECT $5, id, NOW(), 'moved', $2, factory_id, line_id, node_id, $3, '', state, ''
                 FROM moved
             ), continued AS (
                 INSERT INTO unit_continuations (record_id, changes, chain)
                 SELECT $5, $6, $7 FROM moved
             )
             SELECT {UNIT_COLUMNS} FROM moved"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(user_id)
            .bind(&found.from)
            .bind(&found.to)
            .bind(Uuid::new_v4().to_string())
            .bind(&found.changes)
            .bind(&found.chain)
            .bind(&found.exit_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("continue unit of work"))?;
        self.settle(id, row).await
    }

    async fn reject_unit(&self, id: &str, user_id: &str, reason: &str) -> Result<Move> {
        let sql = format!(
            "WITH moved AS (
                 UPDATE units_of_work
                 SET state = 'rejected', reason = $2, updated_at = NOW()
                 WHERE id = $1 AND place = 'factory' AND state = 'in_progress'
                 RETURNING {UNIT_COLUMNS}
             ), journal AS (
                 INSERT INTO unit_journal ({JOURNAL_COLUMNS})
                 SELECT $4, id, NOW(), 'state', $3, factory_id, line_id, node_id, '',
                        'in_progress', 'rejected', reason
                 FROM moved
             )
             SELECT {UNIT_COLUMNS} FROM moved"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(reason)
            .bind(user_id)
            .bind(Uuid::new_v4().to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("reject unit of work"))?;
        self.settle(id, row).await
    }

    async fn list_handoffs(&self, unit_id: &str) -> Result<Vec<Handoff>> {
        let sql =
            format!("SELECT {HANDOFF_COLUMNS} FROM unit_handoffs WHERE unit_id = $1 ORDER BY seq");
        let rows = sqlx::query(trusted(&sql))
            .bind(unit_id)
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list handoffs"))?;
        rows.iter().map(handoff).collect()
    }
}

#[async_trait]
impl FactoryStore for PgStore {
    async fn create_factory(&self, factory: &Factory) -> Result<()> {
        const C: &str = "create factory";
        check_links(&factory.lines).map_err(|err| Error::data(C, err.to_string()))?;
        check_feeds(&factory.lines, &factory.entries, &factory.exits)
            .map_err(|err| Error::data(C, err.to_string()))?;
        let mut tx = self.pool.begin().await.map_err(Error::query(C))?;
        let sql =
            format!("INSERT INTO factories ({FACTORY_COLUMNS}) VALUES ($1, $2, $3, $4, $5, $6)");
        sqlx::query(trusted(&sql))
            .bind(&factory.id)
            .bind(&factory.project_id)
            .bind(&factory.name)
            .bind(&factory.created_by)
            .bind(factory.created_at)
            .bind(factory.updated_at)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        for (position, line) in (0_i32..).zip(&factory.lines) {
            sqlx::query(
                "INSERT INTO factory_lines
                     (factory_id, automation_id, position, kind, name, body, harness, model, router, x, y, next)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
            )
            .bind(&factory.id)
            .bind(&line.automation_id)
            .bind(position)
            .bind(line.kind.as_str())
            .bind(stored_name(line))
            .bind(&line.body)
            .bind(line.harness.map_or("", Harness::as_str))
            .bind(&line.model)
            .bind(router_text(line)?)
            .bind(line.at.map(|p| p.x))
            .bind(line.at.map(|p| p.y))
            .bind(next_text(line)?)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        }
        insert_entries(&mut tx, &factory.id, &factory.entries, C).await?;
        insert_exits(&mut tx, &factory.id, &factory.exits, C).await?;
        tx.commit().await.map_err(Error::query(C))
    }

    async fn revise_factory(
        &self,
        id: &str,
        name: &str,
        entries: &[Entry],
        exits: &[Exit],
        lines: &[Line],
        at: DateTime<Utc>,
    ) -> Result<Revision> {
        let line_ids: Vec<&str> = lines.iter().map(|l| l.automation_id.as_str()).collect();
        const C: &str = "revise factory";
        check_links(lines).map_err(|err| Error::data(C, err.to_string()))?;
        check_feeds(lines, entries, exits).map_err(|err| Error::data(C, err.to_string()))?;
        let mut tx = self.pool.begin().await.map_err(Error::query(C))?;
        let renamed = sqlx::query("UPDATE factories SET name = $2, updated_at = $3 WHERE id = $1")
            .bind(id)
            .bind(name)
            .bind(at)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        if renamed.rows_affected() == 0 {
            return Ok(Revision::Missing);
        }
        let dropped = sqlx::query(
            "DELETE FROM factory_lines WHERE factory_id = $1 AND automation_id <> ALL($2)",
        )
        .bind(id)
        .bind(&line_ids)
        .execute(&mut *tx)
        .await;
        match dropped {
            Ok(_) => {}
            Err(sqlx::Error::Database(db)) if db.is_foreign_key_violation() => {
                return Ok(Revision::InUse);
            }
            Err(source) => {
                return Err(Error::Query { context: C, source });
            }
        }
        for (position, line) in (0_i32..).zip(lines) {
            sqlx::query(
                "INSERT INTO factory_lines
                     (factory_id, automation_id, position, kind, name, body, harness, model, router, x, y, next)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
                 ON CONFLICT (factory_id, automation_id) DO UPDATE SET
                     position = EXCLUDED.position, kind = EXCLUDED.kind, name = EXCLUDED.name,
                     body = EXCLUDED.body, harness = EXCLUDED.harness, model = EXCLUDED.model,
                     router = EXCLUDED.router, x = EXCLUDED.x, y = EXCLUDED.y,
                     next = EXCLUDED.next",
            )
            .bind(id)
            .bind(&line.automation_id)
            .bind(position)
            .bind(line.kind.as_str())
            .bind(stored_name(line))
            .bind(&line.body)
            .bind(line.harness.map_or("", Harness::as_str))
            .bind(&line.model)
            .bind(router_text(line)?)
            .bind(line.at.map(|p| p.x))
            .bind(line.at.map(|p| p.y))
            .bind(next_text(line)?)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        }
        let exit_ids: Vec<&str> = exits.iter().map(|e| e.id.as_str()).collect();
        let held: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM units_of_work
             WHERE factory_id = $1 AND place = 'factory' AND node_id <> ''
               AND node_id <> ALL($2))",
        )
        .bind(id)
        .bind(&exit_ids)
        .fetch_one(&mut *tx)
        .await
        .map_err(Error::query(C))?;
        if held {
            return Ok(Revision::InUse);
        }
        sqlx::query("DELETE FROM factory_entries WHERE factory_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        insert_entries(&mut tx, id, entries, C).await?;
        sqlx::query("DELETE FROM factory_exits WHERE factory_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        insert_exits(&mut tx, id, exits, C).await?;
        tx.commit().await.map_err(Error::query(C))?;
        Ok(self
            .get_factory(id)
            .await?
            .map_or(Revision::Missing, |f| Revision::Revised(Box::new(f))))
    }

    async fn get_factory(&self, id: &str) -> Result<Option<Factory>> {
        let sql = format!("SELECT {FACTORY_COLUMNS} FROM factories WHERE id = $1");
        let Some(row) = sqlx::query(trusted(&sql))
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("get factory"))?
        else {
            return Ok(None);
        };
        let lines = self
            .lines_of(Some(id))
            .await?
            .remove(id)
            .unwrap_or_default();
        let entries = self
            .entries_of(Some(id))
            .await?
            .remove(id)
            .unwrap_or_default();
        let exits = self
            .exits_of(Some(id))
            .await?
            .remove(id)
            .unwrap_or_default();
        factory(&row, entries, exits, lines).map(Some)
    }

    async fn list_factories<'a>(&self, project_id: Option<&'a str>) -> Result<Vec<Factory>> {
        let sql = format!(
            "SELECT {FACTORY_COLUMNS} FROM factories
             WHERE $1 = '' OR project_id = $1
             ORDER BY created_at, id"
        );
        let rows = sqlx::query(trusted(&sql))
            .bind(project_id.unwrap_or_default())
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list factories"))?;
        let mut lines = self.lines_of(None).await?;
        let mut entries = self.entries_of(None).await?;
        let mut exits = self.exits_of(None).await?;
        rows.iter()
            .map(|row| {
                let id: String = get(row, "id", "scan factory")?;
                factory(
                    row,
                    entries.remove(&id).unwrap_or_default(),
                    exits.remove(&id).unwrap_or_default(),
                    lines.remove(&id).unwrap_or_default(),
                )
            })
            .collect()
    }

    async fn delete_factory(&self, id: &str) -> Result<Removal> {
        let deleted = sqlx::query(
            "DELETE FROM factories
             WHERE id = $1
               AND NOT EXISTS (SELECT 1 FROM units_of_work
                               WHERE place = 'factory' AND factory_id = $1)",
        )
        .bind(id)
        .execute(&self.pool)
        .await;
        match deleted {
            Ok(done) if done.rows_affected() > 0 => Ok(Removal::Removed),
            Ok(_) => Ok(if self.get_factory(id).await?.is_some() {
                Removal::InUse
            } else {
                Removal::Missing
            }),
            Err(sqlx::Error::Database(db)) if db.is_foreign_key_violation() => Ok(Removal::InUse),
            Err(source) => Err(Error::Query {
                context: "delete factory",
                source,
            }),
        }
    }
}

fn stored_name(line: &Line) -> &str {
    match line.kind {
        LineKind::Workflow => "",
        LineKind::Script | LineKind::Agent | LineKind::Router => &line.name,
    }
}

fn point(row: &PgRow, context: &'static str) -> Result<Option<Point>> {
    let x: Option<i32> = get(row, "x", context)?;
    let y: Option<i32> = get(row, "y", context)?;
    Ok(Point::optional(x, y))
}

fn form_text(entry: &Entry) -> Result<String> {
    match &entry.form {
        Some(form) => serde_json::to_string(form).map_err(Error::json("encode form")),
        None => Ok(String::new()),
    }
}

fn form_of(row: &PgRow, context: &'static str) -> Result<Option<Form>> {
    let raw: String = get(row, "form", context)?;
    if raw.is_empty() {
        return Ok(None);
    }
    serde_json::from_str(&raw)
        .map(Some)
        .map_err(Error::json(context))
}

fn line_ids_text(exit: &Exit) -> Result<String> {
    serde_json::to_string(&exit.line_ids).map_err(Error::json("encode exit lines"))
}

fn line_ids_of(row: &PgRow, context: &'static str) -> Result<Vec<String>> {
    let raw: String = get(row, "line_ids", context)?;
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str(&raw).map_err(Error::json(context))
}

fn next_text(line: &Line) -> Result<String> {
    serde_json::to_string(&line.next).map_err(Error::json("encode line links"))
}

fn next_of(row: &PgRow, context: &'static str) -> Result<Vec<String>> {
    let raw: String = get(row, "next", context)?;
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str(&raw).map_err(Error::json(context))
}

fn router_text(line: &Line) -> Result<String> {
    match &line.router {
        Some(router) => serde_json::to_string(router).map_err(Error::json("encode router")),
        None => Ok(String::new()),
    }
}

fn router_of(row: &PgRow, context: &'static str) -> Result<Option<Router>> {
    let raw: String = get(row, "router", context)?;
    if raw.is_empty() {
        return Ok(None);
    }
    serde_json::from_str(&raw)
        .map(Some)
        .map_err(Error::json(context))
}

fn harness_of(row: &PgRow, context: &'static str) -> Result<Option<Harness>> {
    let raw: String = get(row, "harness", context)?;
    if raw.is_empty() {
        return Ok(None);
    }
    Harness::parse(&raw)
        .map(Some)
        .map_err(|err| Error::data(context, err.to_string()))
}
