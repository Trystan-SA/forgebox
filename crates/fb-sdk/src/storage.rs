use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::plugin::Plugin;
use crate::provider::Message;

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

#[async_trait]
pub trait TaskStore: Send + Sync {
    async fn create_task(&self, task: &TaskRecord) -> Result<()>;
    async fn get_task(&self, id: &str) -> Result<TaskRecord>;
    async fn update_task(&self, task: &TaskRecord) -> Result<()>;
    async fn list_tasks(&self, filter: &TaskFilter) -> Result<Vec<TaskRecord>>;
}

#[async_trait]
pub trait SessionStore: Send + Sync {
    async fn create_session(&self, session: &SessionRecord) -> Result<()>;
    async fn get_session(&self, id: &str) -> Result<SessionRecord>;
    async fn update_session(&self, session: &SessionRecord) -> Result<()>;
    async fn list_sessions(&self, filter: &SessionFilter) -> Result<Vec<SessionRecord>>;
    async fn append_message(&self, session_id: &str, msg: &Message) -> Result<()>;
    async fn get_transcript(&self, session_id: &str) -> Result<Vec<Message>>;
}

#[async_trait]
pub trait AuditStore: Send + Sync {
    async fn log_audit_entry(&self, entry: &AuditEntry) -> Result<()>;
    async fn list_audit_entries(&self, filter: &AuditFilter) -> Result<Vec<AuditEntry>>;
}

#[async_trait]
pub trait UserStore: Send + Sync {
    async fn get_user(&self, id: &str) -> Result<UserRecord>;
    async fn get_user_by_email(&self, email: &str) -> Result<UserRecord>;
    async fn create_user(&self, user: &UserRecord) -> Result<()>;
    async fn list_users(&self) -> Result<Vec<UserRecord>>;
    async fn count_users(&self) -> Result<i64>;
}

#[async_trait]
pub trait AppStore: Send + Sync {
    async fn create_app(&self, app: &AppRecord) -> Result<()>;
    async fn get_app(&self, id: &str) -> Result<AppRecord>;
    async fn update_app(&self, app: &AppRecord) -> Result<()>;
    async fn delete_app(&self, id: &str) -> Result<()>;
    async fn list_apps(&self, filter: &AppFilter) -> Result<Vec<AppRecord>>;
}

#[async_trait]
pub trait AutomationStore: Send + Sync {
    async fn create_automation(&self, automation: &AutomationRecord) -> Result<()>;
    async fn get_automation(&self, id: &str) -> Result<AutomationRecord>;
    async fn update_automation(&self, automation: &AutomationRecord) -> Result<()>;
    async fn delete_automation(&self, id: &str) -> Result<()>;
    async fn list_automations(&self, filter: &AutomationFilter) -> Result<Vec<AutomationRecord>>;
}

#[async_trait]
pub trait ProviderStore: Send + Sync {
    async fn create_provider(&self, p: &ProviderRecord) -> Result<()>;
    async fn get_provider(&self, id: &str) -> Result<ProviderRecord>;
    async fn update_provider(&self, p: &ProviderRecord) -> Result<()>;
    async fn delete_provider(&self, id: &str) -> Result<()>;
    async fn list_providers(&self) -> Result<Vec<ProviderRecord>>;
}

#[async_trait]
pub trait AgentStore: Send + Sync {
    async fn create_agent(&self, agent: &AgentRecord) -> Result<()>;
    async fn get_agent(&self, id: &str) -> Result<AgentRecord>;
    async fn update_agent(&self, agent: &AgentRecord) -> Result<()>;
    async fn delete_agent(&self, id: &str) -> Result<()>;
    async fn list_agents(&self, filter: &AgentFilter) -> Result<Vec<AgentRecord>>;
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskRecord {
    pub id: String,
    pub status: TaskStatus,
    pub prompt: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub result: String,
    pub provider: String,
    pub model: String,
    pub user_id: String,
    pub session_id: String,
    pub cost: f64,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub created_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TaskStatus {
    #[default]
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "canceled")]
    Cancelled,
    #[serde(rename = "interrupted")]
    Interrupted,
}

impl TaskStatus {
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskFilter {
    pub user_id: Option<String>,
    pub status: Option<TaskStatus>,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionRecord {
    pub id: String,
    pub user_id: String,
    pub provider: String,
    pub model: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionFilter {
    pub user_id: Option<String>,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AuditEntry {
    pub id: String,
    pub timestamp: DateTime<Utc>,
    pub user_id: String,
    pub task_id: String,
    pub action: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tool: String,
    pub decision: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditFilter {
    pub user_id: Option<String>,
    pub task_id: Option<String>,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserRecord {
    pub id: String,
    pub name: String,
    pub email: String,
    #[serde(skip)]
    pub password_hash: String,
    pub role: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub team_ids: Vec<String>,
    pub disabled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationRecord {
    pub id: String,
    pub name: String,
    pub description: String,
    pub created_by: String,
    pub sharing: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub team_id: String,
    pub trigger: String,
    pub nodes: String,
    pub edges: String,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutomationFilter {
    pub user_id: Option<String>,
    pub team_id: Option<String>,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppStatus {
    #[default]
    Draft,
    Deploying,
    Running,
    Stopped,
    Error,
}

impl AppStatus {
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppRecord {
    pub id: String,
    pub name: String,
    pub description: String,
    pub created_by: String,
    pub sharing: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub team_id: String,
    pub status: AppStatus,
    pub tools: String,
    pub config: String,
    pub url: String,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppFilter {
    pub user_id: Option<String>,
    pub team_id: Option<String>,
    pub status: Option<AppStatus>,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderRecord {
    pub id: String,
    #[serde(rename = "type")]
    pub provider_type: String,
    pub name: String,
    #[serde(skip)]
    pub config_encrypted: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentRecord {
    pub id: String,
    pub name: String,
    pub description: String,
    pub system_prompt: String,
    pub provider: String,
    pub model: String,
    pub tools: String,
    pub sharing: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub team_id: String,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentFilter {
    pub user_id: Option<String>,
    pub team_id: Option<String>,
    pub limit: i64,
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
            provider_type: "anthropic-api".into(),
            ..Default::default()
        };
        let user_json = serde_json::to_string(&user).unwrap();
        let provider_json = serde_json::to_string(&provider).unwrap();
        assert!(!user_json.contains("password"));
        assert!(!provider_json.contains("config_encrypted"));
        assert!(provider_json.contains("\"type\":\"anthropic-api\""));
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
