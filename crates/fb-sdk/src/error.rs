use std::sync::Arc;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}: provider auth failed")]
    Auth(String),

    #[error("{0}: provider rate limit")]
    RateLimit(String),

    #[error("{0}: provider input too large")]
    InputTooLarge(String),

    #[error("{0}: provider transient error")]
    Transient(String),

    #[error("{0}: provider cli backend error")]
    CliBackend(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("invalid config: {0}")]
    Config(String),

    #[error("{0}")]
    Credential(String),

    #[error("{context}")]
    Http {
        context: String,
        #[source]
        source: Option<reqwest::Error>,
    },

    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },

    #[error("json: {0}")]
    Json(#[from] serde_json::Error),

    #[error("{context}")]
    Other {
        context: String,
        #[source]
        source: Option<Box<dyn std::error::Error + Send + Sync>>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Auth,
    RateLimit,
    InputTooLarge,
    Transient,
    CliBackend,
}

impl Error {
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

    pub fn other(context: impl Into<String>) -> Self {
        Self::Other {
            context: context.into(),
            source: None,
        }
    }

    pub fn wrap(
        context: impl Into<String>,
        source: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self::Other {
            context: context.into(),
            source: Some(Box::new(source)),
        }
    }

    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }
}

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
