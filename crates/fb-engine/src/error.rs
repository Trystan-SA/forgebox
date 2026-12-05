//! Errors of the engine.

/// Result alias of this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why an engine operation could not be carried out. A run that ends because
/// the provider or the sandbox failed is not an error: it is reported as a
/// failed [`RunReport`](crate::RunReport).
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The worker no longer holds the claim of the task: it was reclaimed
    /// after missed heartbeats, or the task is no longer running. Nothing
    /// more is written for this run (specs 14.3.3).
    #[error("engine: claim of task {task_id} lost")]
    ClaimLost {
        /// The task.
        task_id: String,
    },

    /// A storage operation failed. If the journal could not be written, the
    /// run stops (specs 15.2.4); its claim expires and another worker
    /// resumes it.
    #[error("engine: {context}: {source}")]
    Store {
        /// What was being attempted.
        context: &'static str,
        /// Storage error.
        #[source]
        source: fb_storage::Error,
    },

    /// The journal of a run does not describe a state the engine can rebuild.
    #[error("engine: journal of task {task_id} is inconsistent: {message}")]
    Journal {
        /// The task.
        task_id: String,
        /// What is wrong.
        message: String,
    },

    /// A journal payload could not be encoded or decoded.
    #[error("engine: {context}: {source}")]
    Payload {
        /// What was being converted.
        context: &'static str,
        /// JSON error.
        #[source]
        source: serde_json::Error,
    },

    /// The operating system could not provide random bytes for an id.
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
