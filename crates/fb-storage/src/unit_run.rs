use async_trait::async_trait;
use chrono::{DateTime, Utc};
use fb_workbench::Meter;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Succeeded,
    Failed,
    Stopped,
}

impl RunStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        Ok(match raw {
            "running" => Self::Running,
            "succeeded" => Self::Succeeded,
            "failed" => Self::Failed,
            "stopped" => Self::Stopped,
            other => {
                return Err(Error::data(
                    "run status",
                    format!("unknown value {other:?}"),
                ));
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Proceed,
    Pause,
    Stop,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Given {
    pub answer: String,
    pub changes: String,
    pub origin: String,
    pub answers: Vec<LineAnswer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineAnswer {
    pub line_id: String,
    pub line_name: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UnitRun {
    pub id: String,
    pub unit_id: String,
    pub factory_id: String,
    pub line_id: String,
    pub line_name: String,
    pub exit_id: String,
    pub model: String,
    pub status: RunStatus,
    pub paused: bool,
    pub activity: String,
    #[serde(skip)]
    pub sandbox_id: String,
    #[serde(skip)]
    pub given: Given,
    #[serde(flatten)]
    pub meter: Meter,
    pub error: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Then {
    Nothing,
    Run(String),
    MoveAndWait(String, String),
    Wait(String),
    Stall(String),
    Deliver(String),
    Reject(String),
    Done(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunEnd {
    pub status: RunStatus,
    pub error: String,
    pub meter: Meter,
    pub then: Then,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress {
    pub model: String,
    pub activity: String,
    pub sandbox_id: String,
    pub agent_working: bool,
    pub meter: Meter,
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait UnitRuns: Send + Sync {
    async fn claim_run<'a>(&self, unit_id: Option<&'a str>) -> Result<Option<UnitRun>>;

    async fn keep_given(&self, id: &str, given: &Given) -> Result<()>;

    async fn keep_left(&self, id: &str, left: &Given) -> Result<()>;

    async fn report_run(&self, id: &str, progress: &Progress) -> Result<Signal>;

    async fn set_paused(&self, unit_id: &str, paused: bool) -> Result<bool>;

    async fn finish_run(&self, id: &str, finish: &RunEnd) -> Result<Option<UnitRun>>;

    async fn lose_runs(&self, unreported_secs: i64, error: &str) -> Result<Vec<UnitRun>>;

    async fn list_runs(&self, unit_id: &str) -> Result<Vec<UnitRun>>;
    async fn changes_of(&self, unit_id: &str) -> Result<Option<String>>;
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case(RunStatus::Running, "running")]
    #[case(RunStatus::Succeeded, "succeeded")]
    #[case(RunStatus::Failed, "failed")]
    #[case(RunStatus::Stopped, "stopped")]
    fn a_status_round_trips_its_name(#[case] status: RunStatus, #[case] name: &str) {
        assert_eq!(status.as_str(), name);
        assert_eq!(RunStatus::parse(name).unwrap(), status);
        assert_eq!(serde_json::to_value(status).unwrap(), name);
    }

    #[test]
    fn an_unknown_status_is_refused() {
        assert!(RunStatus::parse("done").is_err());
    }
}
