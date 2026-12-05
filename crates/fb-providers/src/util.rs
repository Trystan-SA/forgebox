//! Helpers shared by the provider modules.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use fb_sdk::Error;
use serde::Deserialize as _;
use serde_json::{Map, Value};

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Prefixes the context of an SDK error, keeping its category.
pub(crate) fn with_context(prefix: &str, err: Error) -> Error {
    match err {
        Error::Auth(s) => Error::Auth(format!("{prefix}: {s}")),
        Error::RateLimit(s) => Error::RateLimit(format!("{prefix}: {s}")),
        Error::InputTooLarge(s) => Error::InputTooLarge(format!("{prefix}: {s}")),
        Error::Transient(s) => Error::Transient(format!("{prefix}: {s}")),
        Error::CliBackend(s) => Error::CliBackend(format!("{prefix}: {s}")),
        Error::Http { context, source } => Error::Http {
            context: format!("{prefix}: {context}"),
            source,
        },
        Error::Other { context, source } => Error::Other {
            context: format!("{prefix}: {context}"),
            source,
        },
        other => Error::wrap(prefix.to_owned(), other),
    }
}

pub(crate) fn http_err(context: &str, source: reqwest::Error) -> Error {
    Error::Http {
        context: format!("{context}: {source}"),
        source: Some(source),
    }
}

pub(crate) fn str_field<'a>(config: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    config.get(key).and_then(Value::as_str)
}

/// Mirrors Go's `raw["timeout_ms"].(int)`: only integer values count.
pub(crate) fn timeout_ms(config: &Map<String, Value>) -> i64 {
    config
        .get("timeout_ms")
        .and_then(Value::as_i64)
        .unwrap_or(0)
}

pub(crate) fn millis(ms: i64) -> Duration {
    Duration::from_millis(u64::try_from(ms).unwrap_or(0))
}

pub(crate) fn not_initialised(name: &str) -> Error {
    Error::Config(format!("{name}: provider is not initialised"))
}

/// Deserializes JSON `null` as the type's default, like Go's `encoding/json`.
pub(crate) fn null_default<'de, D, T>(de: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + serde::Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(de)?.unwrap_or_default())
}
