use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("sandbox not found: {0}")]
    NotFound(String),
    #[error("sandbox execution timed out after {0:?}")]
    Timeout(Duration),
    #[error("the pool was shut down")]
    Closed,
    #[error("unknown mode {0:?}")]
    UnknownMode(String),
    #[error("the host backend needs a tool registry")]
    ToolsRequired,
    #[error("missing required field(s): {0}")]
    MissingFields(String),
    #[error("the {backend} backend was given a handle of another backend")]
    ForeignHandle { backend: &'static str },
    #[error("boot: {0}")]
    Boot(String),
    #[error("agent: {0}")]
    Agent(String),
    #[error("firecracker api: status={status} body={body}")]
    Api { status: u16, body: String },
}
