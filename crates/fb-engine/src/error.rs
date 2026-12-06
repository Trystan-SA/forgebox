pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("engine: claim of task {task_id} lost")]
    ClaimLost { task_id: String },

    #[error("engine: {context}: {source}")]
    Store {
        context: &'static str,
        #[source]
        source: fb_storage::Error,
    },

    #[error("engine: journal of task {task_id} is inconsistent: {message}")]
    Journal { task_id: String, message: String },

    #[error("engine: {context}: {source}")]
    Payload {
        context: &'static str,
        #[source]
        source: serde_json::Error,
    },

    #[error("engine: random bytes: {0}")]
    Random(#[from] getrandom::Error),
}

impl Error {
    pub(crate) fn store(context: &'static str) -> impl FnOnce(fb_storage::Error) -> Self {
        move |source| match source {
            fb_storage::Error::NotClaimed { task_id, .. } => Self::ClaimLost { task_id },
            source => Self::Store { context, source },
        }
    }

    pub(crate) fn payload(context: &'static str) -> impl FnOnce(serde_json::Error) -> Self {
        move |source| Self::Payload { context, source }
    }

    pub(crate) fn journal(task_id: &str, message: impl Into<String>) -> Self {
        Self::Journal {
            task_id: task_id.to_owned(),
            message: message.into(),
        }
    }
}
