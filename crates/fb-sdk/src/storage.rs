//! Storage plugin trait, the per-domain store traits and their record types.
//!
//! Filters use `None` for "no constraint" (Go: empty string); `limit` and
//! `offset` of 0 mean "unspecified" as in Go. Getters return
//! [`Error::NotFound`](crate::Error::NotFound) when the record is missing
//! (Go surfaced the driver's `sql.ErrNoRows`).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::plugin::Plugin;
use crate::provider::Message;

/// Persistent storage backend: a plugin that implements every store.
pub trait StoragePlugin:
    Plugin
    + TaskStore
    + SessionStore
    + AuditStore
    + UserStore
    + AutomationStore
    + AppStore
    + ProviderStore
    + AgentStore
{
}

impl<T> StoragePlugin for T where
    T: Plugin
        + TaskStore
        + SessionStore
        + AuditStore
        + UserStore
        + AutomationStore
        + AppStore
        + ProviderStore
        + AgentStore
{
}

/// Task persistence.
#[async_trait]
pub trait TaskStore: Send + Sync {
    /// Inserts a task.
    async fn create_task(&self, task: &TaskRecord) -> Result<()>;
    /// Fetches a task by id.
    async fn get_task(&self, id: &str) -> Result<TaskRecord>;
    /// Updates a task.
    async fn update_task(&self, task: &TaskRecord) -> Result<()>;
    /// Lists tasks matching the filter.
    async fn list_tasks(&self, filter: &TaskFilter) -> Result<Vec<TaskRecord>>;
}

/// Session persistence.
#[async_trait]
pub trait SessionStore: Send + Sync {
    /// Inserts a session.
    async fn create_session(&self, session: &SessionRecord) -> Result<()>;
    /// Fetches a session by id.
    async fn get_session(&self, id: &str) -> Result<SessionRecord>;
    /// Updates a session.
    async fn update_session(&self, session: &SessionRecord) -> Result<()>;
    /// Lists sessions matching the filter.
    async fn list_sessions(&self, filter: &SessionFilter) -> Result<Vec<SessionRecord>>;
    /// Appends a message to a session transcript.
    async fn append_message(&self, session_id: &str, msg: &Message) -> Result<()>;
    /// Returns the full transcript of a session.
    async fn get_transcript(&self, session_id: &str) -> Result<Vec<Message>>;
}

/// Audit log persistence.
#[async_trait]
pub trait AuditStore: Send + Sync {
    /// Appends an audit entry.
    async fn log_audit_entry(&self, entry: &AuditEntry) -> Result<()>;
    /// Lists audit entries matching the filter.
    async fn list_audit_entries(&self, filter: &AuditFilter) -> Result<Vec<AuditEntry>>;
}

/// User and team data.
#[async_trait]
pub trait UserStore: Send + Sync {
    /// Fetches a user by id.
    async fn get_user(&self, id: &str) -> Result<UserRecord>;
    /// Fetches a user by email.
    async fn get_user_by_email(&self, email: &str) -> Result<UserRecord>;
    /// Inserts a user.
    async fn create_user(&self, user: &UserRecord) -> Result<()>;
    /// Lists all users.
    async fn list_users(&self) -> Result<Vec<UserRecord>>;
    /// Counts users.
    async fn count_users(&self) -> Result<i64>;
}

/// App persistence.
#[async_trait]
pub trait AppStore: Send + Sync {
    /// Inserts an app.
    async fn create_app(&self, app: &AppRecord) -> Result<()>;
    /// Fetches an app by id.
    async fn get_app(&self, id: &str) -> Result<AppRecord>;
    /// Updates an app.
    async fn update_app(&self, app: &AppRecord) -> Result<()>;
    /// Deletes an app.
    async fn delete_app(&self, id: &str) -> Result<()>;
    /// Lists apps matching the filter.
    async fn list_apps(&self, filter: &AppFilter) -> Result<Vec<AppRecord>>;
}

/// Automation persistence.
#[async_trait]
pub trait AutomationStore: Send + Sync {
    /// Inserts an automation.
    async fn create_automation(&self, automation: &AutomationRecord) -> Result<()>;
    /// Fetches an automation by id.
    async fn get_automation(&self, id: &str) -> Result<AutomationRecord>;
    /// Updates an automation.
    async fn update_automation(&self, automation: &AutomationRecord) -> Result<()>;
    /// Deletes an automation.
    async fn delete_automation(&self, id: &str) -> Result<()>;
    /// Lists automations matching the filter.
    async fn list_automations(&self, filter: &AutomationFilter) -> Result<Vec<AutomationRecord>>;
}

/// Persistence of user-configured LLM provider credentials.
///
/// Providers are global to the install. `ProviderRecord::config_encrypted` is
/// an AEAD-sealed envelope; the store never sees plaintext secrets.
#[async_trait]
pub trait ProviderStore: Send + Sync {
    /// Inserts a provider.
    async fn create_provider(&self, p: &ProviderRecord) -> Result<()>;
    /// Fetches a provider by id.
    async fn get_provider(&self, id: &str) -> Result<ProviderRecord>;
    /// Updates a provider.
    async fn update_provider(&self, p: &ProviderRecord) -> Result<()>;
    /// Deletes a provider.
    async fn delete_provider(&self, id: &str) -> Result<()>;
    /// Lists all providers.
    async fn list_providers(&self) -> Result<Vec<ProviderRecord>>;
}

/// Agent persistence (see specs/1.0.0-agents.md).
#[async_trait]
pub trait AgentStore: Send + Sync {
    /// Inserts an agent.
    async fn create_agent(&self, agent: &AgentRecord) -> Result<()>;
    /// Fetches an agent by id.
    async fn get_agent(&self, id: &str) -> Result<AgentRecord>;
    /// Updates an agent.
    async fn update_agent(&self, agent: &AgentRecord) -> Result<()>;
    /// Deletes an agent.
    async fn delete_agent(&self, id: &str) -> Result<()>;
    /// Lists agents matching the filter.
    async fn list_agents(&self, filter: &AgentFilter) -> Result<Vec<AgentRecord>>;
}

/// A stored task.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskRecord {
    /// Task id.
    pub id: String,
    /// Lifecycle state.
    pub status: TaskStatus,
    /// User prompt.
    pub prompt: String,
    /// Final result text.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub result: String,
    /// Provider name.
    pub provider: String,
    /// Model id.
    pub model: String,
    /// Owner user id.
    pub user_id: String,
    /// Session id.
    pub session_id: String,
    /// Accumulated cost.
    pub cost: f64,
    /// Input tokens.
    pub tokens_in: i64,
    /// Output tokens.
    pub tokens_out: i64,
    /// Creation time.
    pub created_at: DateTime<Utc>,
    /// Start time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<DateTime<Utc>>,
    /// Completion time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<DateTime<Utc>>,
    /// Failure message.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// Lifecycle state of a task.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TaskStatus {
    /// Waiting to run.
    #[default]
    #[serde(rename = "pending")]
    Pending,
    /// Running.
    #[serde(rename = "running")]
    Running,
    /// Finished successfully.
    #[serde(rename = "completed")]
    Completed,
    /// Finished with an error.
    #[serde(rename = "failed")]
    Failed,
    /// Canceled (wire value spelled "canceled").
    #[serde(rename = "canceled")]
    Cancelled,
    /// Stopped before its end with its journal intact; it can continue
    /// (specs 15.3.3). Not a failure.
    #[serde(rename = "interrupted")]
    Interrupted,
}

impl TaskStatus {
    /// Wire string of the status.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "canceled",
            Self::Interrupted => "interrupted",
        }
    }
}

/// Criteria for listing tasks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskFilter {
    /// Restrict to a user.
    pub user_id: Option<String>,
    /// Restrict to a status.
    pub status: Option<TaskStatus>,
    /// Page size; 0 means unspecified.
    pub limit: i64,
    /// Page offset.
    pub offset: i64,
}

/// A stored session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionRecord {
    /// Session id.
    pub id: String,
    /// Owner user id.
    pub user_id: String,
    /// Provider name.
    pub provider: String,
    /// Model id.
    pub model: String,
    /// Creation time.
    pub created_at: DateTime<Utc>,
    /// Last update time.
    pub updated_at: DateTime<Utc>,
}

/// Criteria for listing sessions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionFilter {
    /// Restrict to a user.
    pub user_id: Option<String>,
    /// Page size; 0 means unspecified.
    pub limit: i64,
    /// Page offset.
    pub offset: i64,
}

/// A permission decision or significant action.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AuditEntry {
    /// Entry id.
    pub id: String,
    /// When it happened.
    pub timestamp: DateTime<Utc>,
    /// Acting user id.
    pub user_id: String,
    /// Task id.
    pub task_id: String,
    /// Action name.
    pub action: String,
    /// Tool name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tool: String,
    /// "allow" or "deny".
    pub decision: String,
    /// Reason for the decision.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// Criteria for listing audit entries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditFilter {
    /// Restrict to a user.
    pub user_id: Option<String>,
    /// Restrict to a task.
    pub task_id: Option<String>,
    /// Page size; 0 means unspecified.
    pub limit: i64,
    /// Page offset.
    pub offset: i64,
}

/// A stored user.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserRecord {
    /// User id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Email address.
    pub email: String,
    /// Password hash; never serialized.
    #[serde(skip)]
    pub password_hash: String,
    /// "admin", "developer", "operator" or "viewer".
    pub role: String,
    /// Team memberships.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub team_ids: Vec<String>,
    /// True when the account is disabled.
    pub disabled: bool,
}

/// A stored automation workflow.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationRecord {
    /// Automation id.
    pub id: String,
    /// Name.
    pub name: String,
    /// Description.
    pub description: String,
    /// Creator user id.
    pub created_by: String,
    /// "personal", "team" or "org".
    pub sharing: String,
    /// Owning team.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub team_id: String,
    /// JSON blob.
    pub trigger: String,
    /// JSON blob (Svelte Flow nodes).
    pub nodes: String,
    /// JSON blob (Svelte Flow edges).
    pub edges: String,
    /// Whether it is enabled.
    pub enabled: bool,
    /// Creation time.
    pub created_at: DateTime<Utc>,
    /// Last update time.
    pub updated_at: DateTime<Utc>,
}

/// Criteria for listing automations.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutomationFilter {
    /// Restrict to a user.
    pub user_id: Option<String>,
    /// Restrict to a team.
    pub team_id: Option<String>,
    /// Page size; 0 means unspecified.
    pub limit: i64,
    /// Page offset.
    pub offset: i64,
}

/// Lifecycle state of an app.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppStatus {
    /// Not yet deployed.
    #[default]
    Draft,
    /// Being deployed.
    Deploying,
    /// Running.
    Running,
    /// Stopped.
    Stopped,
    /// Failed.
    Error,
}

impl AppStatus {
    /// Wire string of the status.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Deploying => "deploying",
            Self::Running => "running",
            Self::Stopped => "stopped",
            Self::Error => "error",
        }
    }
}

/// A stored internal tool app.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppRecord {
    /// App id.
    pub id: String,
    /// Name.
    pub name: String,
    /// Description.
    pub description: String,
    /// Creator user id.
    pub created_by: String,
    /// "personal", "team" or "org".
    pub sharing: String,
    /// Owning team.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub team_id: String,
    /// Lifecycle state.
    pub status: AppStatus,
    /// JSON array of granted tools.
    pub tools: String,
    /// JSON blob for VM/model config.
    pub config: String,
    /// Iframe URL when running.
    pub url: String,
    /// Whether it is enabled.
    pub enabled: bool,
    /// Creation time.
    pub created_at: DateTime<Utc>,
    /// Last update time.
    pub updated_at: DateTime<Utc>,
}

/// Criteria for listing apps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppFilter {
    /// Restrict to a user.
    pub user_id: Option<String>,
    /// Restrict to a team.
    pub team_id: Option<String>,
    /// Restrict to a status.
    pub status: Option<AppStatus>,
    /// Page size; 0 means unspecified.
    pub limit: i64,
    /// Page offset.
    pub offset: i64,
}

/// One configured provider instance.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderRecord {
    /// Provider id.
    pub id: String,
    /// Implementation type, e.g. "anthropic" (JSON key `type`).
    #[serde(rename = "type")]
    pub provider_type: String,
    /// Unique user-supplied display name, used as registry key.
    pub name: String,
    /// AEAD-sealed JSON of the provider config; never serialized.
    #[serde(skip)]
    pub config_encrypted: String,
    /// Creation time.
    pub created_at: DateTime<Utc>,
    /// Last update time.
    pub updated_at: DateTime<Utc>,
}

/// A stored agent. `tools` is a JSON-encoded array of tool names.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentRecord {
    /// Agent id.
    pub id: String,
    /// Name.
    pub name: String,
    /// Description.
    pub description: String,
    /// System prompt.
    pub system_prompt: String,
    /// Provider name.
    pub provider: String,
    /// Model id.
    pub model: String,
    /// JSON array of tool names.
    pub tools: String,
    /// "personal", "team" or "org".
    pub sharing: String,
    /// Owning team.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub team_id: String,
    /// Creator user id.
    pub created_by: String,
    /// Creation time.
    pub created_at: DateTime<Utc>,
    /// Last update time.
    pub updated_at: DateTime<Utc>,
}

/// Criteria for listing agents.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentFilter {
    /// Restrict to a user.
    pub user_id: Option<String>,
    /// Restrict to a team.
    pub team_id: Option<String>,
    /// Page size; 0 means unspecified.
    pub limit: i64,
    /// Page offset.
    pub offset: i64,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn task_status_wire_values() {
        let cases = [
            (TaskStatus::Pending, "pending"),
            (TaskStatus::Running, "running"),
            (TaskStatus::Completed, "completed"),
            (TaskStatus::Failed, "failed"),
            (TaskStatus::Cancelled, "canceled"),
            (TaskStatus::Interrupted, "interrupted"),
        ];
        for (status, want) in cases {
            assert_eq!(serde_json::to_value(status).unwrap(), json!(want));
            assert_eq!(status.as_str(), want);
        }
    }

    #[test]
    fn app_status_wire_values() {
        let cases = [
            (AppStatus::Draft, "draft"),
            (AppStatus::Deploying, "deploying"),
            (AppStatus::Running, "running"),
            (AppStatus::Stopped, "stopped"),
            (AppStatus::Error, "error"),
        ];
        for (status, want) in cases {
            assert_eq!(serde_json::to_value(status).unwrap(), json!(want));
            assert_eq!(status.as_str(), want);
        }
    }

    #[test]
    fn secrets_are_never_serialized() {
        let user = UserRecord {
            password_hash: "h".into(),
            ..Default::default()
        };
        let provider = ProviderRecord {
            config_encrypted: "c".into(),
            provider_type: "anthropic".into(),
            ..Default::default()
        };
        let user_json = serde_json::to_string(&user).unwrap();
        let provider_json = serde_json::to_string(&provider).unwrap();
        assert!(!user_json.contains("password"));
        assert!(!provider_json.contains("config_encrypted"));
        assert!(provider_json.contains("\"type\":\"anthropic\""));
    }

    #[test]
    fn task_record_omits_empty() {
        let value = serde_json::to_value(TaskRecord::default()).unwrap();
        let obj = value.as_object().unwrap();
        for key in ["result", "started_at", "completed_at", "error"] {
            assert!(!obj.contains_key(key), "{key}");
        }
        assert_eq!(obj["status"], "pending");
    }
}
