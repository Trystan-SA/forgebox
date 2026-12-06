use async_trait::async_trait;
use sqlx::postgres::PgRow;

use crate::error::{Error, Result};
use crate::rows::{get, trusted};
use crate::skill::{Attach, Rewrite, Saved, Scope, Shift, Skill, SkillStore, Use};
use crate::store::PgStore;
use crate::work::Removal;

const SKILL_COLUMNS: &str = "id, project_id, name, description, instructions, scope, owner, \
     created_by, created_at, updated_at";

fn skill(row: &PgRow) -> Result<Skill> {
    const C: &str = "scan skill";
    Ok(Skill {
        id: get(row, "id", C)?,
        project_id: get(row, "project_id", C)?,
        name: get(row, "name", C)?,
        description: get(row, "description", C)?,
        instructions: get(row, "instructions", C)?,
        scope: Scope::parse(&get::<String>(row, "scope", C)?)?,
        owner: get(row, "owner", C)?,
        created_by: get(row, "created_by", C)?,
        created_at: get(row, "created_at", C)?,
        updated_at: get(row, "updated_at", C)?,
    })
}

fn name_clash(err: &sqlx::Error) -> bool {
    matches!(err, sqlx::Error::Database(db) if db.is_unique_violation())
}

#[async_trait]
impl SkillStore for PgStore {
    async fn create_skill(&self, new: &Skill) -> Result<Saved> {
        let sql = format!(
            "INSERT INTO skills ({SKILL_COLUMNS})
             SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9, $10
             WHERE $6 = 'project' OR NOT EXISTS (
                 SELECT 1 FROM skills WHERE project_id = $2 AND scope = 'project' AND name = $3)"
        );
        let done = sqlx::query(trusted(&sql))
            .bind(&new.id)
            .bind(&new.project_id)
            .bind(&new.name)
            .bind(&new.description)
            .bind(&new.instructions)
            .bind(new.scope.as_str())
            .bind(&new.owner)
            .bind(&new.created_by)
            .bind(new.created_at)
            .bind(new.updated_at)
            .execute(&self.pool)
            .await;
        match done {
            Ok(done) if done.rows_affected() > 0 => Ok(Saved::Saved(new.clone())),
            Ok(_) => Ok(Saved::NameTaken),
            Err(err) if name_clash(&err) => Ok(Saved::NameTaken),
            Err(source) => Err(Error::Query {
                context: "create skill",
                source,
            }),
        }
    }

    async fn get_skill(&self, id: &str) -> Result<Option<Skill>> {
        let sql = format!("SELECT {SKILL_COLUMNS} FROM skills WHERE id = $1");
        sqlx::query(trusted(&sql))
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("get skill"))?
            .as_ref()
            .map(skill)
            .transpose()
    }

    async fn list_skills(&self, project_id: &str, user_id: &str) -> Result<Vec<Skill>> {
        let sql = format!(
            "SELECT {SKILL_COLUMNS} FROM skills
             WHERE project_id = $1 AND (scope = 'project' OR owner = $2)
             ORDER BY name, scope, id"
        );
        sqlx::query(trusted(&sql))
            .bind(project_id)
            .bind(user_id)
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list skills"))?
            .iter()
            .map(skill)
            .collect()
    }

    async fn rewrite_skill(&self, id: &str, user_id: &str, rewrite: &Rewrite) -> Result<Saved> {
        let sql = format!(
            "UPDATE skills
             SET name = COALESCE($3, name),
                 description = COALESCE($4, description),
                 instructions = COALESCE($5, instructions),
                 updated_at = NOW()
             WHERE id = $1 AND (scope = 'project' OR owner = $2)
               AND ($3::text IS NULL OR scope = 'project' OR NOT EXISTS (
                    SELECT 1 FROM skills p
                    WHERE p.project_id = skills.project_id AND p.scope = 'project' AND p.name = $3))
             RETURNING {SKILL_COLUMNS}"
        );
        let done = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(user_id)
            .bind(rewrite.name.as_ref().map(|name| name.as_str().to_owned()))
            .bind(rewrite.description.as_deref())
            .bind(rewrite.instructions.as_deref())
            .fetch_optional(&self.pool)
            .await;
        match done {
            Ok(Some(row)) => skill(&row).map(Saved::Saved),
            Ok(None) => Ok(match self.get_skill(id).await? {
                Some(current) if current.visible_to(user_id) => Saved::NameTaken,
                _ => Saved::Missing,
            }),
            Err(err) if name_clash(&err) => Ok(Saved::NameTaken),
            Err(source) => Err(Error::Query {
                context: "rewrite skill",
                source,
            }),
        }
    }

    async fn share_skill(&self, id: &str, user_id: &str) -> Result<Shift> {
        let sql = format!(
            "UPDATE skills
             SET scope = 'project', owner = '', updated_at = NOW()
             WHERE id = $1 AND scope = 'personal' AND owner = $2
               AND NOT EXISTS (
                    SELECT 1 FROM skills p
                    WHERE p.project_id = skills.project_id AND p.scope = 'project'
                      AND p.name = skills.name)
             RETURNING {SKILL_COLUMNS}"
        );
        let done = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(user_id)
            .fetch_optional(&self.pool)
            .await;
        match done {
            Ok(Some(row)) => skill(&row).map(Shift::Shifted),
            Ok(None) => self.refused_shift(id, user_id, Scope::Personal).await,
            Err(err) if name_clash(&err) => Ok(Shift::NameTaken),
            Err(source) => Err(Error::Query {
                context: "share skill",
                source,
            }),
        }
    }

    async fn unshare_skill(&self, id: &str, user_id: &str) -> Result<Shift> {
        const C: &str = "unshare skill";
        let mut tx = self.pool.begin().await.map_err(Error::query(C))?;
        let sql = format!(
            "UPDATE skills
             SET scope = 'personal', owner = $2, updated_at = NOW()
             WHERE id = $1 AND scope = 'project'
             RETURNING {SKILL_COLUMNS}"
        );
        let done = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(user_id)
            .fetch_optional(&mut *tx)
            .await;
        let row = match done {
            Ok(row) => row,
            Err(err) if name_clash(&err) => return Ok(Shift::NameTaken),
            Err(source) => return Err(Error::Query { context: C, source }),
        };
        let Some(row) = row else {
            drop(tx);
            return self.refused_shift(id, user_id, Scope::Project).await;
        };
        sqlx::query("DELETE FROM factory_line_skills WHERE skill_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        tx.commit().await.map_err(Error::query(C))?;
        skill(&row).map(Shift::Shifted)
    }

    async fn delete_skill(&self, id: &str, user_id: &str) -> Result<Removal> {
        let done =
            sqlx::query("DELETE FROM skills WHERE id = $1 AND (scope = 'project' OR owner = $2)")
                .bind(id)
                .bind(user_id)
                .execute(&self.pool)
                .await
                .map_err(Error::query("delete skill"))?;
        Ok(if done.rows_affected() > 0 {
            Removal::Removed
        } else {
            Removal::Missing
        })
    }

    async fn skill_uses(&self, id: &str) -> Result<Vec<Use>> {
        const C: &str = "list skill uses";
        sqlx::query(
            "SELECT f.id AS factory_id, f.name AS factory_name, l.automation_id,
                    COALESCE(a.name, '') AS line_name
             FROM factory_line_skills ls
             JOIN factory_lines l
               ON l.factory_id = ls.factory_id AND l.automation_id = ls.automation_id
             JOIN factories f ON f.id = l.factory_id
             LEFT JOIN automations a ON a.id = l.automation_id
             WHERE ls.skill_id = $1
             ORDER BY f.created_at, f.id, l.position",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query(C))?
        .iter()
        .map(|row| {
            Ok(Use {
                factory_id: get(row, "factory_id", C)?,
                factory_name: get(row, "factory_name", C)?,
                automation_id: get(row, "automation_id", C)?,
                line_name: get(row, "line_name", C)?,
            })
        })
        .collect()
    }

    async fn set_line_skills(
        &self,
        factory_id: &str,
        automation_id: &str,
        skill_ids: &[String],
    ) -> Result<Attach> {
        const C: &str = "set line skills";
        let mut tx = self.pool.begin().await.map_err(Error::query(C))?;
        let line = sqlx::query(
            "SELECT 1 FROM factory_lines WHERE factory_id = $1 AND automation_id = $2 FOR UPDATE",
        )
        .bind(factory_id)
        .bind(automation_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(Error::query(C))?;
        if line.is_none() {
            return Ok(Attach::Missing);
        }
        sqlx::query("DELETE FROM factory_line_skills WHERE factory_id = $1 AND automation_id = $2")
            .bind(factory_id)
            .bind(automation_id)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        for (position, skill_id) in (0_i32..).zip(skill_ids) {
            let done = sqlx::query(
                "INSERT INTO factory_line_skills (factory_id, automation_id, skill_id, position)
                 SELECT $1, $2, id, $4 FROM skills WHERE id = $3 AND scope = 'project'",
            )
            .bind(factory_id)
            .bind(automation_id)
            .bind(skill_id)
            .bind(position)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
            if done.rows_affected() == 0 {
                return Ok(Attach::Refused(skill_id.clone()));
            }
        }
        tx.commit().await.map_err(Error::query(C))?;
        Ok(Attach::Set)
    }

    async fn disabled_skills(&self, unit_id: &str) -> Result<Vec<String>> {
        const C: &str = "list disabled skills";
        sqlx::query(
            "SELECT skill_id FROM unit_disabled_skills WHERE unit_id = $1 ORDER BY skill_id",
        )
        .bind(unit_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query(C))?
        .iter()
        .map(|row| get(row, "skill_id", C))
        .collect()
    }

    async fn set_disabled_skills(&self, unit_id: &str, skill_ids: &[String]) -> Result<()> {
        const C: &str = "set disabled skills";
        let mut tx = self.pool.begin().await.map_err(Error::query(C))?;
        sqlx::query("DELETE FROM unit_disabled_skills WHERE unit_id = $1")
            .bind(unit_id)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        for skill_id in skill_ids {
            sqlx::query(
                "INSERT INTO unit_disabled_skills (unit_id, skill_id) VALUES ($1, $2)
                 ON CONFLICT DO NOTHING",
            )
            .bind(unit_id)
            .bind(skill_id)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        }
        tx.commit().await.map_err(Error::query(C))
    }
}

impl PgStore {
    async fn refused_shift(&self, id: &str, user_id: &str, wanted: Scope) -> Result<Shift> {
        Ok(match self.get_skill(id).await? {
            Some(current) if current.visible_to(user_id) => {
                if current.scope == wanted {
                    Shift::NameTaken
                } else {
                    Shift::Refused(current)
                }
            }
            _ => Shift::Missing,
        })
    }
}
