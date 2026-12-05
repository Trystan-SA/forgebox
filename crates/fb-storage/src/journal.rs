//! Types and traits of the task queue, the step journal and the pending human
//! decisions (specs 14.3.3, 15.0.0, 14.3.5). [`PgStore`](crate::PgStore)
//! implements the traits; the engine depends on the traits only.

use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use fb_sdk::{TaskRecord, TaskStatus};
use serde_json::Value;

use crate::error::{Error, Result};

/// Value of the `cause` key of the output of a control step that records an
/// interruption caused by a worker that stopped heartbeating (specs 15.3.2).
/// Only such runs are picked up again automatically (specs 15.4.5).
pub const CAUSE_WORKER_LOST: &str = "worker_lost";

/// Kind of a step (specs 15.1.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StepType {
    /// One LLM response.
    LlmResponse,
    /// A tool call.
    ToolCall,
    /// A skill use.
    SkillUse,
    /// Entering or leaving a workflow node.
    WorkflowNode,
    /// A question put to a person and the answer.
    HumanDecision,
    /// A permission check and its outcome.
    PermissionDecision,
    /// Start, stop, interruption, resume or restart.
    Control,
}

impl StepType {
    /// Value stored in the `step_type` column.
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

/// Status of a journal row (specs 15.2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StepStatus {
    /// Written before an action on the world; the result is not known yet.
    Started,
    /// Written with the result (or alone, for a step that does not act on
    /// the world).
    Finished,
}

impl StepStatus {
    /// Value stored in the `status` column.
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

/// A journal row to append. Its position is assigned by the store.
#[derive(Debug, Clone, PartialEq)]
pub struct NewStep {
    /// The run (task) the step belongs to.
    pub task_id: String,
    /// What kind of step it is.
    pub step_type: StepType,
    /// `Started` or `Finished`.
    pub status: StepStatus,
    /// Position of the step this one is nested under (specs 15.1.3).
    pub parent_position: Option<i64>,
    /// For a `Finished` row of a step that was written as `Started` first,
    /// the position of that row (specs 15.2.3).
    pub started_position: Option<i64>,
    /// Who or what triggered the step.
    pub triggered_by: String,
    /// The worker that executed it. Must be the worker holding the claim.
    pub worker_id: String,
    /// When the step began.
    pub started_at: DateTime<Utc>,
    /// When it ended; `None` for a `Started` row.
    pub ended_at: Option<DateTime<Utc>>,
    /// What was asked (request, tool input, question...).
    pub input: Value,
    /// What came out; `None` for a `Started` row.
    pub output: Option<Value>,
    /// Input tokens spent by this step.
    pub tokens_in: i64,
    /// Output tokens spent by this step.
    pub tokens_out: i64,
    /// Cost of this step.
    pub cost: f64,
}

/// A journal row as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct StepRecord {
    /// Position of the row in the run, from 1, without gaps.
    pub position: i64,
    /// The row.
    pub step: NewStep,
}

/// How a claimed run ended on this worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finish {
    /// `Completed`, `Failed` or `Interrupted`.
    pub status: TaskStatus,
    /// Final result text.
    pub result: String,
    /// Failure message.
    pub error: String,
}

/// The queue of tasks and their claims (specs 14.3.3, 14.3.7).
///
/// Every operation that acts on a claimed task is fenced: it succeeds only
/// while the task is `running` and claimed by the given worker, so a worker
/// that lost its claim cannot write anything.
#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait TaskQueue: Send + Sync {
    /// Claims the oldest claimable task for `worker_id` and returns it
    /// (`status` is `Running`). Claimable: `pending`, or `interrupted` by a
    /// worker that was lost ([`CAUSE_WORKER_LOST`], specs 15.4.5). Safe to call
    /// from many workers at once (`FOR UPDATE SKIP LOCKED`).
    async fn claim_next(&self, worker_id: &str) -> Result<Option<TaskRecord>>;

    /// Like [`TaskQueue::claim_next`] for one task. `None` when the task does
    /// not exist, is not claimable, or another worker was faster.
    async fn claim(&self, task_id: &str, worker_id: &str) -> Result<Option<TaskRecord>>;

    /// Records a heartbeat. `false` when the claim is no longer this
    /// worker's.
    async fn heartbeat(&self, task_id: &str, worker_id: &str) -> Result<bool>;

    /// Ends the claim with `outcome` and derives the task's token and cost
    /// totals from its steps (specs 15.6.0). `false` when the claim is no
    /// longer this worker's.
    async fn finish(&self, task_id: &str, worker_id: &str, outcome: &Finish) -> Result<bool>;

    /// Marks `running` tasks whose heartbeat is older than `stale_after`
    /// (database clock) as `interrupted` and appends to each a finished
    /// control step with `control` as its output, triggered by `detector`
    /// (specs 14.3.3, 15.3.2). Returns the ids. Idempotent and safe on every
    /// replica at once (specs 14.2.6).
    async fn interrupt_lost(
        &self,
        stale_after: Duration,
        detector: &str,
        control: &Value,
    ) -> Result<Vec<String>>;
}

/// The step journal (specs 15.0.0). Append-only (specs 15.2.5): there is no
/// way to edit or delete a step.
#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait JournalStore: Send + Sync {
    /// Appends a row and returns its position. Fails with
    /// [`Error::NotClaimed`] unless `step.worker_id` holds the claim of the
    /// task.
    async fn append_step(&self, step: &NewStep) -> Result<i64>;

    /// The whole journal of a run in position order.
    async fn list_steps(&self, task_id: &str) -> Result<Vec<StepRecord>>;
}

/// State of a pending human decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ApprovalStatus {
    /// Nobody answered yet.
    Pending,
    /// A person approved.
    Approved,
    /// A person denied.
    Denied,
    /// The waiter gave up (timeout) before an answer.
    Canceled,
}

impl ApprovalStatus {
    /// Value stored in the `status` column.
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

/// A human decision to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewApproval {
    /// Unguessable id the dashboard answers with.
    pub id: String,
    /// The run waiting for it.
    pub task_id: String,
    /// The tool call it is about.
    pub tool_call_id: String,
    /// The tool name.
    pub tool: String,
}

/// A stored human decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRecord {
    /// Current state.
    pub status: ApprovalStatus,
    /// Who answered, once answered.
    pub resolved_by: Option<String>,
}

/// Pending human decisions, shared by every replica (specs 14.3.5).
#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait ApprovalStore: Send + Sync {
    /// Stores a new pending decision.
    async fn create_approval(&self, approval: &NewApproval) -> Result<()>;

    /// Answers a pending decision. `false` when it is unknown or already
    /// settled (the first answer wins).
    async fn resolve_approval(&self, id: &str, approved: bool, resolved_by: &str) -> Result<bool>;

    /// Withdraws a pending decision. `false` when it is unknown or already
    /// settled.
    async fn cancel_approval(&self, id: &str) -> Result<bool>;

    /// Reads a decision; `None` when unknown.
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
