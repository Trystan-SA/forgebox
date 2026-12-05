//! Telemetry setup. Everything here is a stub: no OpenTelemetry yet, matching
//! the Go package. Tracing helpers return a guard whose `end` does nothing.

use fb_config::Telemetry;

/// Handle for a span; ending it is currently a no-op.
#[derive(Debug)]
#[must_use = "call end() when the traced operation finishes"]
pub struct SpanGuard(());

impl SpanGuard {
    /// Ends the span.
    pub fn end(self) {}
}

/// Errors from [`init`]. No variant exists yet.
#[derive(Debug, thiserror::Error)]
pub enum Error {}

/// Installs the process-wide `tracing` subscriber: one JSON object per line on
/// stderr (specs architecture rule 5), filtered by `RUST_LOG` (default
/// `info`). Call once, first thing in `main`; later calls are ignored.
pub fn init_logging() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    // An error means a subscriber is already installed: keep it.
    let _ = tracing_subscriber::fmt()
        .json()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

/// Sets up tracing and metrics exporters. No-op when no OTLP endpoint is set.
///
/// # Errors
///
/// Never fails today; the `Result` mirrors the Go signature.
pub fn init(cfg: &Telemetry) -> Result<(), Error> {
    if cfg.otlp_endpoint.is_empty() {
        tracing::debug!("telemetry disabled (no OTLP endpoint)");
        return Ok(());
    }

    // TODO: initialize the OpenTelemetry SDK:
    // - tracer provider with OTLP gRPC exporter
    // - meter provider with OTLP gRPC exporter or Prometheus
    // - set global providers, store a shutdown function

    tracing::info!(endpoint = %cfg.otlp_endpoint, "telemetry initialized");
    Ok(())
}

/// Flushes pending telemetry and closes exporters (nothing is registered yet).
pub fn shutdown() {}

/// Records a span for VM boot time.
pub fn trace_vm_boot(vm_id: &str) -> SpanGuard {
    let _ = vm_id;
    // TODO: start a span "vm.boot" on tracer "forgebox.vm".
    SpanGuard(())
}

/// Records a span for tool execution.
pub fn trace_tool_exec(tool_name: &str) -> SpanGuard {
    let _ = tool_name;
    // TODO: start a span "tool.exec" on tracer "forgebox.tool".
    SpanGuard(())
}

/// Records a span for an LLM provider call.
pub fn trace_provider_call(provider: &str, model: &str) -> SpanGuard {
    let _ = (provider, model);
    // TODO: start a span "provider.call" on tracer "forgebox.provider".
    SpanGuard(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        trace_provider_call("anthropic", "claude").end();
    }
}
