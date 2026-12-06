use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use fb_sdk::{TaskRecord, TaskStatus};
use serde_json::Value;

use crate::error::{Error, Result};

pub const CAUSE_WORKER_LOST: &str = "worker_lost";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StepType {
    LlmResponse,
    ToolCall,
    SkillUse,
    WorkflowNode,
    HumanDecision,
    PermissionDecision,
    Control,
}

impl StepType {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LlmResponse => "llm_response",
            Self::ToolCall => "tool_call",
            Self::SkillUse => "skill_use",
            Self::WorkflowNode => "workflow_node",
            Self::HumanDecision => "human_decision",
            Self::PermissionDecision => "permission_decision",
            Self::Control => "control",
        }
    }

    pub(crate) fn parse(raw: &str) -> Result<Self> {
        Ok(match raw {
            "llm_response" => Self::LlmResponse,
            "tool_call" => Self::ToolCall,
            "skill_use" => Self::SkillUse,
            "workflow_node" => Self::WorkflowNode,
            "human_decision" => Self::HumanDecision,
            "permission_decision" => Self::PermissionDecision,
            "control" => Self::Control,
            other => {
                return Err(Error::data("step type", format!("unknown value {other:?}")));
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StepStatus {
    Started,
    Finished,
}

impl StepStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Started => "started",
            Self::Finished => "finished",
        }
    }

    pub(crate) fn parse(raw: &str) -> Result<Self> {
        Ok(match raw {
            "started" => Self::Started,
            "finished" => Self::Finished,
            other => {
                return Err(Error::data(
                    "step status",
                    format!("unknown value {other:?}"),
                ));
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewStep {
    pub task_id: String,
    pub step_type: StepType,
    pub status: StepStatus,
    pub parent_position: Option<i64>,
    pub started_position: Option<i64>,
    pub triggered_by: String,
    pub worker_id: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    pub input: Value,
    pub output: Option<Value>,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cost: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepRecord {
    pub position: i64,
    pub step: NewStep,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finish {
    pub status: TaskStatus,
    pub result: String,
    pub error: String,
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait TaskQueue: Send + Sync {
    async fn claim_next(&self, worker_id: &str) -> Result<Option<TaskRecord>>;

    async fn claim(&self, task_id: &str, worker_id: &str) -> Result<Option<TaskRecord>>;

    async fn heartbeat(&self, task_id: &str, worker_id: &str) -> Result<bool>;

    async fn finish(&self, task_id: &str, worker_id: &str, outcome: &Finish) -> Result<bool>;

    async fn interrupt_lost(
        &self,
        stale_after: Duration,
        detector: &str,
        control: &Value,
    ) -> Result<Vec<String>>;
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait JournalStore: Send + Sync {
    async fn append_step(&self, step: &NewStep) -> Result<i64>;

    async fn list_steps(&self, task_id: &str) -> Result<Vec<StepRecord>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ApprovalStatus {
    Pending,
    Approved,
    Denied,
    Canceled,
}

impl ApprovalStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Denied => "denied",
            Self::Canceled => "canceled",
        }
    }

    pub(crate) fn parse(raw: &str) -> Result<Self> {
        Ok(match raw {
            "pending" => Self::Pending,
            "approved" => Self::Approved,
            "denied" => Self::Denied,
            "canceled" => Self::Canceled,
            other => {
                return Err(Error::data(
                    "approval status",
                    format!("unknown value {other:?}"),
                ));
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewApproval {
    pub id: String,
    pub task_id: String,
    pub tool_call_id: String,
    pub tool: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRecord {
    pub status: ApprovalStatus,
    pub resolved_by: Option<String>,
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait ApprovalStore: Send + Sync {
    async fn create_approval(&self, approval: &NewApproval) -> Result<()>;

    async fn resolve_approval(&self, id: &str, approved: bool, resolved_by: &str) -> Result<bool>;

    async fn cancel_approval(&self, id: &str) -> Result<bool>;

    async fn get_approval(&self, id: &str) -> Result<Option<ApprovalRecord>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_type_round_trips_and_rejects_unknown() {
        for ty in [
            StepType::LlmResponse,
            StepType::ToolCall,
            StepType::SkillUse,
            StepType::WorkflowNode,
            StepType::HumanDecision,
            StepType::PermissionDecision,
            StepType::Control,
        ] {
            assert_eq!(StepType::parse(ty.as_str()).unwrap(), ty);
        }
        assert!(StepType::parse("llm").is_err());
    }

    #[test]
    fn step_status_round_trips_and_rejects_unknown() {
        for status in [StepStatus::Started, StepStatus::Finished] {
            assert_eq!(StepStatus::parse(status.as_str()).unwrap(), status);
        }
        assert!(StepStatus::parse("done").is_err());
    }

    #[test]
    fn approval_status_round_trips_and_rejects_unknown() {
        for status in [
            ApprovalStatus::Pending,
            ApprovalStatus::Approved,
            ApprovalStatus::Denied,
            ApprovalStatus::Canceled,
        ] {
            assert_eq!(ApprovalStatus::parse(status.as_str()).unwrap(), status);
        }
        assert!(ApprovalStatus::parse("cancelled").is_err());
    }
}
