//! Error type of the storage crate.

/// Result alias used inside the crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Storage failures.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The connection pool could not be opened.
    #[error("connect postgres: {0}")]
    Connect(#[source] sqlx::Error),

    /// A migration statement failed. Nothing of the migration batch is kept.
    #[error("postgres migration: {context}: {source}")]
    Migrate {
        /// The step that failed (statement text, or lock/commit).
        context: String,
        /// Driver error.
        #[source]
        source: sqlx::Error,
    },

    /// A query failed.
    #[error("{context}: {source}")]
    Query {
        /// What was being attempted, e.g. `create task`.
        context: &'static str,
        /// Driver error.
        #[source]
        source: sqlx::Error,
    },

    /// A requested record does not exist.
    #[error("{0}: not found")]
    NotFound(&'static str),

    /// The task is not claimed by this worker (never claimed, claim lost to
    /// another worker, or no longer running). Nothing was written.
    #[error("task {task_id} is not claimed by worker {worker_id}")]
    NotClaimed {
        /// The task.
        task_id: String,
        /// The worker that tried to act on it.
        worker_id: String,
    },

    /// A stored value could not be turned into a record field, or the other
    /// way round.
    #[error("{context}: {message}")]
    Data {
        /// What was being converted.
        context: &'static str,
        /// Why it failed.
        message: String,
    },

    /// JSON column encode or decode failure.
    #[error("{context}: {source}")]
    Json {
        /// What was being converted.
        context: &'static str,
        /// Underlying error.
        #[source]
        source: serde_json::Error,
    },
}

impl Error {
    pub(crate) fn query(context: &'static str) -> impl FnOnce(sqlx::Error) -> Self {
        move |source| Self::Query { context, source }
    }

    pub(crate) fn data(context: &'static str, message: impl Into<String>) -> Self {
        Self::Data {
            context,
            message: message.into(),
        }
    }

    pub(crate) fn json(context: &'static str) -> impl FnOnce(serde_json::Error) -> Self {
        move |source| Self::Json { context, source }
    }
}

impl From<Error> for fb_sdk::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::NotFound(what) => Self::NotFound(what.to_owned()),
            other => Self::wrap(other.to_string(), other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_found_maps_to_sdk_not_found() {
        let err: fb_sdk::Error = Error::NotFound("task").into();
        assert!(matches!(err, fb_sdk::Error::NotFound(ref w) if w == "task"));
    }

    #[test]
    fn other_errors_keep_message_and_source() {
        let err: fb_sdk::Error = Error::Query {
            context: "create task",
            source: sqlx::Error::PoolTimedOut,
        }
        .into();
        assert!(err.to_string().starts_with("create task: "));
        assert!(std::error::Error::source(&err).is_some());
    }
}
