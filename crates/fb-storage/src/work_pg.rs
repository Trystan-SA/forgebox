use std::collections::HashMap;

use async_trait::async_trait;
use sqlx::postgres::PgRow;
use uuid::Uuid;

use crate::error::{Error, Result};
use crate::rows::{get, text, trusted};
use crate::skill::Ref as SkillRef;
use crate::store::PgStore;
use crate::work::{
    Direction, Edit, Factory, FactoryStore, Handoff, Line, Move, Place, Removal, Unit, UnitFilter,
    UnitState, UnitStore,
};

const UNIT_COLUMNS: &str = "id, project_id, title, request, branch, place, holder, factory_id, \
     line_id, node_id, state, reason, created_by, created_at, updated_at";

const HANDOFF_COLUMNS: &str =
    "id, unit_id, direction, user_id, at, factory_id, line_id, node_id, state, reason";

const FACTORY_COLUMNS: &str = "id, project_id, name, created_by, created_at, updated_at";

fn unit(row: &PgRow) -> Result<Unit> {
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

fn factory(row: &PgRow, lines: Vec<Line>) -> Result<Factory> {
    const C: &str = "scan factory";
    Ok(Factory {
        id: get(row, "id", C)?,
        project_id: get(row, "project_id", C)?,
        name: get(row, "name", C)?,
        lines,
        created_by: get(row, "created_by", C)?,
        created_at: get(row, "created_at", C)?,
        updated_at: get(row, "updated_at", C)?,
    })
}

impl PgStore {
    async fn settle(&self, id: &str, moved: Option<PgRow>) -> Result<Move> {
        if let Some(row) = moved {
            return unit(&row).map(Move::Moved);
        }
        Ok(match self.get_unit(id).await? {
            Some(current) => Move::Refused(current),
            None => Move::Missing,
        })
    }

    async fn lines_of(&self, factory_id: Option<&str>) -> Result<HashMap<String, Vec<Line>>> {
        const C: &str = "list factory lines";
        let rows = sqlx::query(
            "SELECT l.factory_id, l.automation_id, COALESCE(a.name, '') AS name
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
            lines.entry(factory_id).or_default().push(Line {
                automation_id,
                name: get(row, "name", C)?,
                skills: line_skills,
            });
        }
        Ok(lines)
    }
}

#[async_trait]
impl UnitStore for PgStore {
    async fn create_unit(&self, unit: &Unit) -> Result<()> {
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
            .execute(&self.pool)
            .await
            .map_err(Error::query("create unit of work"))?;
        Ok(())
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
             ORDER BY created_at, id"
        );
        let rows = sqlx::query(trusted(&sql))
            .bind(&filter.holder)
            .bind(filter.place.map_or("", Place::as_str))
            .bind(filter.factory_id.as_deref().unwrap_or_default())
            .bind(filter.project_id.as_deref().unwrap_or_default())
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
             )
             SELECT {UNIT_COLUMNS} FROM moved"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(user_id)
            .bind(Uuid::new_v4().to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("take unit of work"))?;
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
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("send unit of work"))?;
        self.settle(id, row).await
    }

    async fn reject_unit(&self, id: &str, reason: &str) -> Result<Move> {
        let sql = format!(
            "UPDATE units_of_work
             SET state = 'rejected', reason = $2, updated_at = NOW()
             WHERE id = $1 AND place = 'factory' AND state = 'in_progress'
             RETURNING {UNIT_COLUMNS}"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(reason)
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
                "INSERT INTO factory_lines (factory_id, automation_id, position)
                 VALUES ($1, $2, $3)",
            )
            .bind(&factory.id)
            .bind(&line.automation_id)
            .bind(position)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        }
        tx.commit().await.map_err(Error::query(C))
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
        factory(&row, lines).map(Some)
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
        rows.iter()
            .map(|row| {
                let id: String = get(row, "id", "scan factory")?;
                factory(row, lines.remove(&id).unwrap_or_default())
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
