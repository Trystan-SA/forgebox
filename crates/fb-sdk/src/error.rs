//! Error type shared by every SDK trait. The first five variants are the Go
//! sentinel errors; each carries the context that Go put in the wrapping
//! `fmt.Errorf` message.

use std::sync::Arc;

/// Result alias used across the SDK.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Failure categories callers can branch on without parsing strings.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Authentication or authorization failure (HTTP 401 or 403).
    #[error("{0}: provider auth failed")]
    Auth(String),

    /// Rate or quota limit (HTTP 429, subscription quota exhaustion).
    #[error("{0}: provider rate limit")]
    RateLimit(String),

    /// Prompt exceeded the model's context window.
    #[error("{0}: provider input too large")]
    InputTooLarge(String),

    /// Likely-retryable failure: 5xx, network error, timeout.
    #[error("{0}: provider transient error")]
    Transient(String),

    /// Failure from a vendor CLI subprocess (non-zero exit, malformed output).
    #[error("{0}: provider cli backend error")]
    CliBackend(String),

    /// A requested record does not exist (Go stores surfaced `sql.ErrNoRows`).
    #[error("not found: {0}")]
    NotFound(String),

    /// Plugin configuration was rejected by `Plugin::init`.
    #[error("invalid config: {0}")]
    Config(String),

    /// Malformed or unusable credential or secret reference.
    #[error("{0}")]
    Credential(String),

    /// HTTP failure that is not classified (transport error, bad status).
    #[error("{context}")]
    Http {
        /// Human-readable description, includes status and body when known.
        context: String,
        /// Underlying transport error, if any.
        #[source]
        source: Option<reqwest::Error>,
    },

    /// I/O failure.
    #[error("{context}: {source}")]
    Io {
        /// What was being attempted.
        context: String,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },

    /// JSON encode or decode failure.
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),

    /// Any other backend failure (storage, plugin, tool).
    #[error("{context}")]
    Other {
        /// Description of the failure.
        context: String,
        /// Underlying error, if any.
        #[source]
        source: Option<Box<dyn std::error::Error + Send + Sync>>,
    },
}

/// Discriminant of the sentinel cases, for callers that only branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// See [`Error::Auth`].
    Auth,
    /// See [`Error::RateLimit`].
    RateLimit,
    /// See [`Error::InputTooLarge`].
    InputTooLarge,
    /// See [`Error::Transient`].
    Transient,
    /// See [`Error::CliBackend`].
    CliBackend,
}

impl Error {
    /// Returns the sentinel category, or `None` for non-sentinel errors.
    pub fn kind(&self) -> Option<ErrorKind> {
        match self {
            Self::Auth(_) => Some(ErrorKind::Auth),
            Self::RateLimit(_) => Some(ErrorKind::RateLimit),
            Self::InputTooLarge(_) => Some(ErrorKind::InputTooLarge),
            Self::Transient(_) => Some(ErrorKind::Transient),
            Self::CliBackend(_) => Some(ErrorKind::CliBackend),
            _ => None,
        }
    }

    /// Builds an [`Error::Other`] with no source.
    pub fn other(context: impl Into<String>) -> Self {
        Self::Other {
            context: context.into(),
            source: None,
        }
    }

    /// Builds an [`Error::Other`] wrapping a source error.
    pub fn wrap(
        context: impl Into<String>,
        source: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self::Other {
            context: context.into(),
            source: Some(Box::new(source)),
        }
    }

    /// Builds an [`Error::Io`].
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }
}

/// Shared handle to an error carried inside a cloneable stream event.
pub type SharedError = Arc<Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_distinguishes_sentinels() {
        let cases = [
            (Error::Auth("x".into()), Some(ErrorKind::Auth)),
            (Error::RateLimit("x".into()), Some(ErrorKind::RateLimit)),
            (
                Error::InputTooLarge("x".into()),
                Some(ErrorKind::InputTooLarge),
            ),
            (Error::Transient("x".into()), Some(ErrorKind::Transient)),
            (Error::CliBackend("x".into()), Some(ErrorKind::CliBackend)),
            (Error::other("x"), None),
            (Error::NotFound("x".into()), None),
        ];
        for (err, want) in cases {
            assert_eq!(err.kind(), want, "{err}");
        }
    }

    #[test]
    fn display_keeps_go_messages() {
        assert_eq!(
            Error::Auth("http 401: nope".into()).to_string(),
            "http 401: nope: provider auth failed"
        );
        assert_eq!(
            Error::Transient("http 502".into()).to_string(),
            "http 502: provider transient error"
        );
    }
}
