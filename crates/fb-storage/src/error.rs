pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("connect postgres: {0}")]
    Connect(#[source] sqlx::Error),

    #[error("postgres migration: {context}: {source}")]
    Migrate {
        context: String,
        #[source]
        source: sqlx::Error,
    },

    #[error("{context}: {source}")]
    Query {
        context: &'static str,
        #[source]
        source: sqlx::Error,
    },

    #[error("{0}: not found")]
    NotFound(&'static str),

    #[error("task {task_id} is not claimed by worker {worker_id}")]
    NotClaimed { task_id: String, worker_id: String },

    #[error("{context}: {message}")]
    Data {
        context: &'static str,
        message: String,
    },

    #[error("{context}: {source}")]
    Json {
        context: &'static str,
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
