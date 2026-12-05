//! Shared HTTP client construction: rustls with a pure-Rust crypto provider and the
//! system trust store, so the binary builds and links statically for musl without a C
//! toolchain.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rustls::{ClientConfig, RootCertStore};
use tracing::warn;

fn tls_config() -> Result<Arc<ClientConfig>, rustls::Error> {
    static CONFIG: OnceLock<Result<Arc<ClientConfig>, rustls::Error>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let mut roots = RootCertStore::empty();
            let loaded = rustls_native_certs::load_native_certs();
            for err in &loaded.errors {
                warn!(error = %err, "failed to load a system root certificate");
            }
            let (added, ignored) = roots.add_parsable_certificates(loaded.certs);
            if ignored > 0 {
                warn!(
                    added,
                    ignored, "ignored unparsable system root certificates"
                );
            }
            let config =
                ClientConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider()))
                    .with_safe_default_protocol_versions()?
                    .with_root_certificates(roots)
                    .with_no_client_auth();
            Ok(Arc::new(config))
        })
        .clone()
}

/// Builds a client; `timeout` bounds the whole request including the body.
pub(crate) fn client(timeout: Option<Duration>) -> Result<reqwest::Client, String> {
    let config = tls_config().map_err(|err| format!("tls setup: {err}"))?;
    let mut builder = reqwest::Client::builder().use_preconfigured_tls((*config).clone());
    if let Some(timeout) = timeout {
        builder = builder.timeout(timeout);
    }
    builder.build().map_err(|err| err.without_url().to_string())
}
