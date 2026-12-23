use async_trait::async_trait;
use chrono::{DateTime, Utc};
use fb_workbench::{Agent, Purpose, State, Step};
use serde::{Serialize, Serializer};

use crate::error::Result;

fn step_or_empty<S: Serializer>(
    step: &Option<Step>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    serializer.serialize_str(step.map_or("", Step::as_str))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Session {
    pub id: String,
    pub unit_id: String,
    pub agent: Agent,
    pub purpose: Purpose,
    pub state: State,
    #[serde(serialize_with = "step_or_empty")]
    pub step: Option<Step>,
    pub reason: String,
    pub sandbox_id: String,
    pub preview_port: Option<u16>,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
}

impl Session {
    #[must_use]
    pub fn starting(
        id: &str,
        unit_id: &str,
        agent: Agent,
        user_id: &str,
        at: DateTime<Utc>,
    ) -> Self {
        Self {
            id: id.to_owned(),
            unit_id: unit_id.to_owned(),
            agent,
            purpose: Purpose::Work,
            state: State::Starting,
            step: State::Starting.step(),
            reason: String::new(),
            sandbox_id: String::new(),
            preview_port: None,
            created_by: user_id.to_owned(),
            created_at: at,
            updated_at: at,
            ended_at: None,
        }
    }

    #[must_use]
    pub fn previewing(id: &str, unit_id: &str, user_id: &str, at: DateTime<Utc>) -> Self {
        Self {
            purpose: Purpose::Preview,
            ..Self::starting(id, unit_id, Agent::Claude, user_id, at)
        }
    }

    #[must_use]
    pub fn is_active(&self) -> bool {
        self.state.is_active()
    }

    #[must_use]
    pub fn preview_ready(&self) -> bool {
        self.state == State::Ready && self.preview_port.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    Started(Session),
    Active(Session),
    NotOnWorkbench,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done(Session),
    Missing,
    Refused(Session),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deletion {
    Deleted,
    Missing,
    NotOnWorkbench,
    SandboxHeld,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub state: State,
    pub step: Option<Step>,
    pub reason: String,
    pub sandbox_id: Option<String>,
    pub preview_port: Option<u16>,
}

impl Change {
    #[must_use]
    pub fn to(state: State) -> Self {
        Self {
            state,
            step: state.step(),
            reason: String::new(),
            sandbox_id: None,
            preview_port: None,
        }
    }
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait Store: Send + Sync {
    async fn start_session(&self, session: &Session) -> Result<Start>;
    async fn get_session(&self, id: &str) -> Result<Option<Session>>;
    async fn session_of_unit(&self, unit_id: &str) -> Result<Option<Session>>;
    async fn advance_session(&self, id: &str, from: State, change: &Change) -> Result<Outcome>;
    async fn end_session(
        &self,
        id: &str,
        state: State,
        step: Option<Step>,
        reason: &str,
    ) -> Result<Outcome>;
    async fn release_sandbox(&self, id: &str) -> Result<Outcome>;
    async fn ready_sessions(&self) -> Result<Vec<Session>>;
    async fn sessions_to_destroy(&self) -> Result<Vec<Session>>;
    async fn delete_unit(&self, unit_id: &str, user_id: &str) -> Result<Deletion>;
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn at() -> DateTime<Utc> {
        DateTime::<Utc>::from_timestamp(1_700_000_000, 0).unwrap()
    }

    #[test]
    fn a_new_session_is_starting_at_its_boot_step() {
        let session = Session::starting("s1", "u1", Agent::Copilot, "ana", at());
        assert_eq!(session.state, State::Starting);
        assert_eq!(session.step, Some(Step::Boot));
        assert!(session.is_active());
        assert_eq!(session.sandbox_id, "");
        assert_eq!(session.ended_at, None);
        assert_eq!(session.created_at, session.updated_at);
    }

    #[test]
    fn it_serializes_with_empty_strings_and_nulls_as_the_spec_says() {
        let mut session = Session::starting("s1", "u1", Agent::Copilot, "ana", at());
        let value = serde_json::to_value(&session).unwrap();
        assert_eq!(value["agent"], "copilot");
        assert_eq!(value["state"], "starting");
        assert_eq!(value["step"], "boot");
        assert_eq!(value["reason"], "");
        assert_eq!(value["preview_port"], json!(null));
        assert_eq!(value["ended_at"], json!(null));
        session.state = State::Ready;
        session.step = None;
        assert_eq!(serde_json::to_value(&session).unwrap()["step"], "");
    }

    #[test]
    fn the_preview_needs_a_ready_session_and_a_port() {
        let mut session = Session::starting("s1", "u1", Agent::Copilot, "ana", at());
        session.preview_port = Some(3000);
        assert!(!session.preview_ready());
        session.state = State::Ready;
        assert!(session.preview_ready());
        session.preview_port = None;
        assert!(!session.preview_ready());
    }

    #[test]
    fn a_change_to_a_state_carries_that_states_step() {
        let change = Change::to(State::Installing);
        assert_eq!(change.step, Some(Step::Install));
        assert_eq!(change.sandbox_id, None);
        assert_eq!(Change::to(State::Ready).step, None);
    }
}
