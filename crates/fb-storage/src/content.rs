//! Automations, apps, providers and agents.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use fb_sdk::{
    AgentFilter, AgentRecord, AgentStore, AppFilter, AppRecord, AppStore, AutomationFilter,
    AutomationRecord, AutomationStore, ProviderRecord, ProviderStore,
};
use sqlx::{Postgres, QueryBuilder, postgres::PgRow};
use uuid::Uuid;

use crate::codec::parse_app_status;
use crate::error::{Error, Result};
use crate::rows::{get, require, text};
use crate::store::PgStore;

/// Visibility rule shared by automations, apps and agents: the creator, the
/// whole org, or the team stored in the user's `team_ids` column. The user id
/// is bound twice because the SQL text uses it twice.
fn push_visibility(qb: &mut QueryBuilder<Postgres>, user_id: &str) {
    qb.push(" AND (created_by = ")
        .push_bind(user_id.to_owned())
        .push(" OR sharing = 'org' OR (sharing = 'team' AND team_id IN (SELECT team_ids FROM users WHERE id = ")
        .push_bind(user_id.to_owned())
        .push(")))");
}

fn push_limit(qb: &mut QueryBuilder<Postgres>, limit: i64) {
    if limit > 0 {
        qb.push(" LIMIT ").push_bind(limit);
    }
}

// --- Automations ---

const AUTOMATION_COLUMNS: &str = "id, name, description, created_by, sharing, team_id, trigger_config, nodes, edges, enabled, created_at, updated_at";

fn automation_row(row: &PgRow) -> Result<AutomationRecord> {
    const C: &str = "scan automation";
    Ok(AutomationRecord {
        id: get(row, "id", C)?,
        name: get(row, "name", C)?,
        description: get(row, "description", C)?,
        created_by: get(row, "created_by", C)?,
        sharing: get(row, "sharing", C)?,
        team_id: text(row, "team_id", C)?,
        trigger: get(row, "trigger_config", C)?,
        nodes: get(row, "nodes", C)?,
        edges: get(row, "edges", C)?,
        enabled: get(row, "enabled", C)?,
        created_at: get(row, "created_at", C)?,
        updated_at: get(row, "updated_at", C)?,
    })
}

pub(crate) fn list_automations_query(filter: &AutomationFilter) -> QueryBuilder<Postgres> {
    let mut qb = QueryBuilder::new(format!(
        "SELECT {AUTOMATION_COLUMNS} FROM automations WHERE 1=1"
    ));
    if let Some(user_id) = &filter.user_id {
        push_visibility(&mut qb, user_id);
    }
    qb.push(" ORDER BY updated_at DESC");
    push_limit(&mut qb, filter.limit);
    qb
}

#[async_trait]
impl AutomationStore for PgStore {
    async fn create_automation(&self, a: &AutomationRecord) -> fb_sdk::Result<()> {
        sqlx::query(
            "INSERT INTO automations (id, name, description, created_by, sharing, team_id, trigger_config, nodes, edges, enabled, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(&a.id)
        .bind(&a.name)
        .bind(&a.description)
        .bind(&a.created_by)
        .bind(&a.sharing)
        .bind(&a.team_id)
        .bind(&a.trigger)
        .bind(&a.nodes)
        .bind(&a.edges)
        .bind(a.enabled)
        .bind(a.created_at)
        .bind(a.updated_at)
        .execute(&self.pool)
        .await
        .map_err(Error::query("create automation"))?;
        Ok(())
    }

    async fn get_automation(&self, id: &str) -> fb_sdk::Result<AutomationRecord> {
        let row = sqlx::query(crate::rows::trusted(&format!(
            "SELECT {AUTOMATION_COLUMNS} FROM automations WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("get automation"))?;
        Ok(automation_row(&require(row, "automation")?)?)
    }

    async fn update_automation(&self, a: &AutomationRecord) -> fb_sdk::Result<()> {
        sqlx::query(
            "UPDATE automations SET name=$1, description=$2, sharing=$3, team_id=$4, trigger_config=$5, nodes=$6, edges=$7, enabled=$8, updated_at=$9
             WHERE id=$10",
        )
        .bind(&a.name)
        .bind(&a.description)
        .bind(&a.sharing)
        .bind(&a.team_id)
        .bind(&a.trigger)
        .bind(&a.nodes)
        .bind(&a.edges)
        .bind(a.enabled)
        .bind(a.updated_at)
        .bind(&a.id)
        .execute(&self.pool)
        .await
        .map_err(Error::query("update automation"))?;
        Ok(())
    }

    async fn delete_automation(&self, id: &str) -> fb_sdk::Result<()> {
        sqlx::query("DELETE FROM automations WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(Error::query("delete automation"))?;
        Ok(())
    }

    async fn list_automations(
        &self,
        filter: &AutomationFilter,
    ) -> fb_sdk::Result<Vec<AutomationRecord>> {
        let rows = list_automations_query(filter)
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list automations"))?;
        Ok(rows.iter().map(automation_row).collect::<Result<_>>()?)
    }
}

// --- Apps ---

const APP_COLUMNS: &str = "id, name, description, created_by, sharing, team_id, status, tools, config, url, enabled, created_at, updated_at";

fn app_row(row: &PgRow) -> Result<AppRecord> {
    const C: &str = "scan app";
    Ok(AppRecord {
        id: get(row, "id", C)?,
        name: get(row, "name", C)?,
        description: get(row, "description", C)?,
        created_by: get(row, "created_by", C)?,
        sharing: get(row, "sharing", C)?,
        team_id: text(row, "team_id", C)?,
        status: parse_app_status(&get::<String>(row, "status", C)?)?,
        tools: get(row, "tools", C)?,
        config: get(row, "config", C)?,
        url: get(row, "url", C)?,
        enabled: get(row, "enabled", C)?,
        created_at: get(row, "created_at", C)?,
        updated_at: get(row, "updated_at", C)?,
    })
}

pub(crate) fn list_apps_query(filter: &AppFilter) -> QueryBuilder<Postgres> {
    let mut qb = QueryBuilder::new(format!("SELECT {APP_COLUMNS} FROM apps WHERE 1=1"));
    if let Some(user_id) = &filter.user_id {
        push_visibility(&mut qb, user_id);
    }
    if let Some(status) = filter.status {
        qb.push(" AND status = ")
            .push_bind(status.as_str().to_owned());
    }
    qb.push(" ORDER BY updated_at DESC");
    push_limit(&mut qb, filter.limit);
    qb
}

#[async_trait]
impl AppStore for PgStore {
    async fn create_app(&self, app: &AppRecord) -> fb_sdk::Result<()> {
        sqlx::query(
            "INSERT INTO apps (id, name, description, created_by, sharing, team_id, status, tools, config, url, enabled, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
        )
        .bind(&app.id)
        .bind(&app.name)
        .bind(&app.description)
        .bind(&app.created_by)
        .bind(&app.sharing)
        .bind(&app.team_id)
        .bind(app.status.as_str())
        .bind(&app.tools)
        .bind(&app.config)
        .bind(&app.url)
        .bind(app.enabled)
        .bind(app.created_at)
        .bind(app.updated_at)
        .execute(&self.pool)
        .await
        .map_err(Error::query("create app"))?;
        Ok(())
    }

    async fn get_app(&self, id: &str) -> fb_sdk::Result<AppRecord> {
        let row = sqlx::query(crate::rows::trusted(&format!(
            "SELECT {APP_COLUMNS} FROM apps WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("get app"))?;
        Ok(app_row(&require(row, "app")?)?)
    }

    async fn update_app(&self, app: &AppRecord) -> fb_sdk::Result<()> {
        sqlx::query(
            "UPDATE apps SET name=$1, description=$2, sharing=$3, team_id=$4, status=$5, tools=$6, config=$7, url=$8, enabled=$9, updated_at=$10
             WHERE id=$11",
        )
        .bind(&app.name)
        .bind(&app.description)
        .bind(&app.sharing)
        .bind(&app.team_id)
        .bind(app.status.as_str())
        .bind(&app.tools)
        .bind(&app.config)
        .bind(&app.url)
        .bind(app.enabled)
        .bind(app.updated_at)
        .bind(&app.id)
        .execute(&self.pool)
        .await
        .map_err(Error::query("update app"))?;
        Ok(())
    }

    async fn delete_app(&self, id: &str) -> fb_sdk::Result<()> {
        sqlx::query("DELETE FROM apps WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(Error::query("delete app"))?;
        Ok(())
    }

    async fn list_apps(&self, filter: &AppFilter) -> fb_sdk::Result<Vec<AppRecord>> {
        let rows = list_apps_query(filter)
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list apps"))?;
        Ok(rows.iter().map(app_row).collect::<Result<_>>()?)
    }
}

// --- Providers ---

const PROVIDER_COLUMNS: &str = "id, type, name, config_encrypted, created_at, updated_at";

fn provider_row(row: &PgRow) -> Result<ProviderRecord> {
    const C: &str = "scan provider";
    Ok(ProviderRecord {
        id: get(row, "id", C)?,
        provider_type: get(row, "type", C)?,
        name: get(row, "name", C)?,
        config_encrypted: get(row, "config_encrypted", C)?,
        created_at: get(row, "created_at", C)?,
        updated_at: get(row, "updated_at", C)?,
    })
}

impl PgStore {
    /// Inserts a provider and returns the stored record. A blank id is
    /// generated and zero timestamps are set to now, as the Go store did by
    /// mutating its argument. `config_encrypted` is stored as given (an
    /// `fb-crypto` envelope).
    pub async fn insert_provider(&self, p: &ProviderRecord) -> Result<ProviderRecord> {
        let now = Utc::now();
        let mut stored = p.clone();
        if stored.id.is_empty() {
            stored.id = Uuid::new_v4().to_string();
        }
        if stored.created_at == DateTime::<Utc>::default() {
            stored.created_at = now;
        }
        if stored.updated_at == DateTime::<Utc>::default() {
            stored.updated_at = now;
        }
        sqlx::query(
            "INSERT INTO providers (id, type, name, config_encrypted, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(&stored.id)
        .bind(&stored.provider_type)
        .bind(&stored.name)
        .bind(&stored.config_encrypted)
        .bind(stored.created_at)
        .bind(stored.updated_at)
        .execute(&self.pool)
        .await
        .map_err(Error::query("create provider"))?;
        Ok(stored)
    }

    /// Updates a provider, stamping `updated_at` with now, and returns the
    /// stored record.
    pub async fn modify_provider(&self, p: &ProviderRecord) -> Result<ProviderRecord> {
        let mut stored = p.clone();
        stored.updated_at = Utc::now();
        sqlx::query(
            "UPDATE providers SET type=$1, name=$2, config_encrypted=$3, updated_at=$4 WHERE id=$5",
        )
        .bind(&stored.provider_type)
        .bind(&stored.name)
        .bind(&stored.config_encrypted)
        .bind(stored.updated_at)
        .bind(&stored.id)
        .execute(&self.pool)
        .await
        .map_err(Error::query("update provider"))?;
        Ok(stored)
    }
}

#[async_trait]
impl ProviderStore for PgStore {
    /// See [`PgStore::insert_provider`] to learn the generated id.
    async fn create_provider(&self, p: &ProviderRecord) -> fb_sdk::Result<()> {
        self.insert_provider(p).await?;
        Ok(())
    }

    async fn get_provider(&self, id: &str) -> fb_sdk::Result<ProviderRecord> {
        let row = sqlx::query(crate::rows::trusted(&format!(
            "SELECT {PROVIDER_COLUMNS} FROM providers WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("get provider"))?;
        Ok(provider_row(&require(row, "provider")?)?)
    }

    async fn update_provider(&self, p: &ProviderRecord) -> fb_sdk::Result<()> {
        self.modify_provider(p).await?;
        Ok(())
    }

    async fn delete_provider(&self, id: &str) -> fb_sdk::Result<()> {
        sqlx::query("DELETE FROM providers WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(Error::query("delete provider"))?;
        Ok(())
    }

    async fn list_providers(&self) -> fb_sdk::Result<Vec<ProviderRecord>> {
        let rows = sqlx::query(crate::rows::trusted(&format!(
            "SELECT {PROVIDER_COLUMNS} FROM providers ORDER BY created_at ASC"
        )))
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query("list providers"))?;
        Ok(rows.iter().map(provider_row).collect::<Result<_>>()?)
    }
}

// --- Agents ---

const AGENT_COLUMNS: &str = "id, name, description, system_prompt, provider, model, tools, sharing, team_id, created_by, created_at, updated_at";

fn agent_row(row: &PgRow) -> Result<AgentRecord> {
    const C: &str = "scan agent";
    Ok(AgentRecord {
        id: get(row, "id", C)?,
        name: get(row, "name", C)?,
        description: get(row, "description", C)?,
        system_prompt: get(row, "system_prompt", C)?,
        provider: get(row, "provider", C)?,
        model: get(row, "model", C)?,
        tools: get(row, "tools", C)?,
        sharing: get(row, "sharing", C)?,
        team_id: text(row, "team_id", C)?,
        created_by: get(row, "created_by", C)?,
        created_at: get(row, "created_at", C)?,
        updated_at: get(row, "updated_at", C)?,
    })
}

/// When `user_id` is `None` the visibility filter is skipped and every agent
/// is returned (background jobs, admin tooling).
pub(crate) fn list_agents_query(filter: &AgentFilter) -> QueryBuilder<Postgres> {
    let mut qb = QueryBuilder::new(format!("SELECT {AGENT_COLUMNS} FROM agents WHERE 1=1"));
    if let Some(user_id) = &filter.user_id {
        push_visibility(&mut qb, user_id);
    }
    qb.push(" ORDER BY updated_at DESC");
    push_limit(&mut qb, filter.limit);
    qb
}

impl PgStore {
    /// Inserts an agent and returns the stored record. A blank id is
    /// generated and zero timestamps are set to now.
    pub async fn insert_agent(&self, agent: &AgentRecord) -> Result<AgentRecord> {
        let now = Utc::now();
        let mut stored = agent.clone();
        if stored.id.is_empty() {
            stored.id = Uuid::new_v4().to_string();
        }
        if stored.created_at == DateTime::<Utc>::default() {
            stored.created_at = now;
        }
        if stored.updated_at == DateTime::<Utc>::default() {
            stored.updated_at = now;
        }
        sqlx::query(
            "INSERT INTO agents (id, name, description, system_prompt, provider, model, tools, sharing, team_id, created_by, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(&stored.id)
        .bind(&stored.name)
        .bind(&stored.description)
        .bind(&stored.system_prompt)
        .bind(&stored.provider)
        .bind(&stored.model)
        .bind(&stored.tools)
        .bind(&stored.sharing)
        .bind(&stored.team_id)
        .bind(&stored.created_by)
        .bind(stored.created_at)
        .bind(stored.updated_at)
        .execute(&self.pool)
        .await
        .map_err(Error::query("create agent"))?;
        Ok(stored)
    }

    /// Updates the mutable fields of an agent, stamping `updated_at` with
    /// now, and returns the stored record.
    pub async fn modify_agent(&self, agent: &AgentRecord) -> Result<AgentRecord> {
        let mut stored = agent.clone();
        stored.updated_at = Utc::now();
        sqlx::query(
            "UPDATE agents SET name=$1, description=$2, system_prompt=$3, provider=$4, model=$5, tools=$6, sharing=$7, team_id=$8, updated_at=$9
             WHERE id=$10",
        )
        .bind(&stored.name)
        .bind(&stored.description)
        .bind(&stored.system_prompt)
        .bind(&stored.provider)
        .bind(&stored.model)
        .bind(&stored.tools)
        .bind(&stored.sharing)
        .bind(&stored.team_id)
        .bind(stored.updated_at)
        .bind(&stored.id)
        .execute(&self.pool)
        .await
        .map_err(Error::query("update agent"))?;
        Ok(stored)
    }
}

#[async_trait]
impl AgentStore for PgStore {
    /// See [`PgStore::insert_agent`] to learn the generated id.
    async fn create_agent(&self, agent: &AgentRecord) -> fb_sdk::Result<()> {
        self.insert_agent(agent).await?;
        Ok(())
    }

    async fn get_agent(&self, id: &str) -> fb_sdk::Result<AgentRecord> {
        let row = sqlx::query(crate::rows::trusted(&format!(
            "SELECT {AGENT_COLUMNS} FROM agents WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("get agent"))?;
        Ok(agent_row(&require(row, "agent")?)?)
    }

    async fn update_agent(&self, agent: &AgentRecord) -> fb_sdk::Result<()> {
        self.modify_agent(agent).await?;
        Ok(())
    }

    async fn delete_agent(&self, id: &str) -> fb_sdk::Result<()> {
        sqlx::query("DELETE FROM agents WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(Error::query("delete agent"))?;
        Ok(())
    }

    async fn list_agents(&self, filter: &AgentFilter) -> fb_sdk::Result<Vec<AgentRecord>> {
        let rows = list_agents_query(filter)
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list agents"))?;
        Ok(rows.iter().map(agent_row).collect::<Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use fb_sdk::AppStatus;

    use super::*;

    const VISIBLE: &str = " AND (created_by = $1 OR sharing = 'org' OR (sharing = 'team' AND team_id IN (SELECT team_ids FROM users WHERE id = $2)))";

    #[test]
    fn agents_without_user_are_unfiltered() {
        let sql = list_agents_query(&AgentFilter::default())
            .sql()
            .as_str()
            .to_string();
        assert!(
            sql.ends_with("FROM agents WHERE 1=1 ORDER BY updated_at DESC"),
            "{sql}"
        );
    }

    #[test]
    fn visibility_clause_is_applied_for_a_user() {
        let agents = AgentFilter {
            user_id: Some("u".into()),
            limit: 3,
            ..AgentFilter::default()
        };
        let sql = list_agents_query(&agents).sql().as_str().to_string();
        assert!(
            sql.ends_with(&format!(
                "WHERE 1=1{VISIBLE} ORDER BY updated_at DESC LIMIT $3"
            )),
            "{sql}"
        );

        let automations = AutomationFilter {
            user_id: Some("u".into()),
            ..AutomationFilter::default()
        };
        assert!(
            list_automations_query(&automations)
                .sql()
                .as_str()
                .ends_with(&format!("WHERE 1=1{VISIBLE} ORDER BY updated_at DESC"))
        );
    }

    #[test]
    fn apps_filter_by_status_after_visibility() {
        let filter = AppFilter {
            user_id: Some("u".into()),
            status: Some(AppStatus::Running),
            ..AppFilter::default()
        };
        let sql = list_apps_query(&filter).sql().as_str().to_string();
        assert!(
            sql.ends_with(&format!(
                "WHERE 1=1{VISIBLE} AND status = $3 ORDER BY updated_at DESC"
            )),
            "{sql}"
        );
    }
}
