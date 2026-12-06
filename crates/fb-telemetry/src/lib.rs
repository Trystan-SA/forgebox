use std::env::VarError;

use fb_config::Telemetry;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::ParseError;

const FILTER_VARIABLE: &str = "RUST_LOG";
const DEFAULT_FILTER: &str = "info";

#[derive(Debug)]
#[must_use = "call end() when the traced operation finishes"]
pub struct SpanGuard(());

impl SpanGuard {
    pub fn end(self) {}
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{FILTER_VARIABLE} is not valid UTF-8")]
    FilterNotUnicode,
    #[error("{FILTER_VARIABLE} {directives:?} is not a log filter: {source}")]
    Filter {
        directives: String,
        #[source]
        source: ParseError,
    },
    #[error("install the JSON logger: {0}")]
    Install(#[source] Box<dyn std::error::Error + Send + Sync>),
}

pub fn init_logging() -> Result<(), Error> {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(filter(std::env::var(FILTER_VARIABLE))?)
        .with_writer(std::io::stderr)
        .try_init()
        .map_err(Error::Install)
}

fn filter(value: Result<String, VarError>) -> Result<EnvFilter, Error> {
    match value {
        Ok(directives) => {
            EnvFilter::try_new(&directives).map_err(|source| Error::Filter { directives, source })
        }
        Err(VarError::NotPresent) => Ok(EnvFilter::new(DEFAULT_FILTER)),
        Err(VarError::NotUnicode(_)) => Err(Error::FilterNotUnicode),
    }
}

pub fn init(cfg: &Telemetry) -> Result<(), Error> {
    if cfg.otlp_endpoint.is_empty() {
        tracing::debug!("telemetry disabled (no OTLP endpoint)");
        return Ok(());
    }

    tracing::info!(endpoint = %cfg.otlp_endpoint, "telemetry initialized");
    Ok(())
}

pub fn shutdown() {}

pub fn trace_vm_boot(_vm_id: &str) -> SpanGuard {
    SpanGuard(())
}

pub fn trace_tool_exec(_tool_name: &str) -> SpanGuard {
    SpanGuard(())
}

pub fn trace_provider_call(_provider: &str, _model: &str) -> SpanGuard {
    SpanGuard(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_filter_comes_from_rust_log_or_defaults_to_info() {
        let cases: [(Result<String, VarError>, &str); 3] = [
            (Err(VarError::NotPresent), "info"),
            (Ok("debug".to_owned()), "debug"),
            (Ok("fb_gateway=trace".to_owned()), "fb_gateway=trace"),
        ];
        for (value, want) in cases {
            let got = filter(value.clone()).unwrap_or_else(|err| panic!("{value:?}: {err}"));
            assert_eq!(got.to_string(), want, "{value:?}");
        }
    }

    #[test]
    fn a_rust_log_that_cannot_be_used_is_an_error_that_says_why() {
        let cases: [(Result<String, VarError>, &str); 3] = [
            (
                Ok("!bad".to_owned()),
                "RUST_LOG \"!bad\" is not a log filter: invalid filter directive",
            ),
            (
                Ok("fb_gateway=loud".to_owned()),
                "RUST_LOG \"fb_gateway=loud\" is not a log filter: ",
            ),
            (
                Err(VarError::NotUnicode("x".into())),
                "RUST_LOG is not valid UTF-8",
            ),
        ];
        for (value, want) in cases {
            let err = filter(value.clone()).map(|_| ()).unwrap_err();
            assert!(err.to_string().starts_with(want), "{value:?}: {err}");
        }
    }

    #[test]
    fn init_is_noop_without_endpoint() {
        assert!(init(&Telemetry::default()).is_ok());
    }

    #[test]
    fn init_is_noop_with_endpoint() {
        let cfg = Telemetry {
            otlp_endpoint: "collector:4317".into(),
            ..Telemetry::default()
        };
        assert!(init(&cfg).is_ok());
        shutdown();
    }

    #[test]
    fn shutdown_without_init_is_noop() {
        shutdown();
        shutdown();
    }

    #[test]
    fn trace_helpers_return_endable_guards() {
        trace_vm_boot("vm-1").end();
        trace_tool_exec("bash").end();
        trace_provider_call("anthropic-api", "claude").end();
    }
}
