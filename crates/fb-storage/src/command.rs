use async_trait::async_trait;
use chrono::{DateTime, Utc};
use fb_workbench::Command;
use serde::Serialize;

use crate::error::Result;
use crate::work::Removal;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectCommand {
    pub id: String,
    pub project_id: String,
    #[serde(flatten)]
    pub command: Command,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kept {
    Kept(ProjectCommand),
    NameTaken,
    Missing,
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait CommandStore: Send + Sync {
    async fn add_command(&self, new: &ProjectCommand) -> Result<Kept>;

    async fn get_command(&self, project_id: &str, id: &str) -> Result<Option<ProjectCommand>>;

    async fn list_commands(&self, project_id: &str) -> Result<Vec<ProjectCommand>>;

    async fn revise_command(&self, project_id: &str, id: &str, revised: &Command) -> Result<Kept>;

    async fn remove_command(&self, project_id: &str, id: &str) -> Result<Removal>;
}
