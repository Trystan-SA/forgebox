use crate::state::{Event, State};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("a session in state {state} cannot take {event}")]
    Transition { state: State, event: Event },
    #[error("unknown agent {0:?}")]
    UnknownAgent(String),
    #[error("unknown step {0:?}")]
    UnknownStep(String),
    #[error("unknown state {0:?}")]
    UnknownState(String),
    #[error("{0}")]
    Backend(String),
    #[error("invalid .forgebox.yml: {0}")]
    Plan(String),
}
