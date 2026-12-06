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

pub(crate) fn client(timeout: Option<Duration>) -> Result<reqwest::Client, String> {
    let config = tls_config().map_err(|err| format!("tls setup: {err}"))?;
    let mut builder = reqwest::Client::builder().use_preconfigured_tls((*config).clone());
    if let Some(timeout) = timeout {
        builder = builder.timeout(timeout);
    }
    builder
        .build()
        .map_err(|err| format!("http client setup: {}", cause_chain(&err.without_url())))
}

pub(crate) fn cause_chain(err: &(dyn std::error::Error + 'static)) -> String {
    let mut text = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        let next = cause.to_string();
        if !text.ends_with(&next) {
            text.push_str(": ");
            text.push_str(&next);
        }
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("{text}")]
    struct Layer {
        text: &'static str,
        #[source]
        source: Option<Box<Layer>>,
    }

    fn layers(texts: &[&'static str]) -> Layer {
        texts
            .iter()
            .copied()
            .rev()
            .fold(None, |source, text| {
                Some(Layer {
                    text,
                    source: source.map(Box::new),
                })
            })
            .unwrap()
    }

    #[rstest::rstest]
    #[case::one(&["error sending request"], "error sending request")]
    #[case::nested(
        &["error sending request", "client error (Connect)", "tcp connect error", "Connection refused (os error 111)"],
        "error sending request: client error (Connect): tcp connect error: Connection refused (os error 111)"
    )]
    #[case::repeated_cause(
        &["dns error: no such host", "no such host"],
        "dns error: no such host"
    )]
    fn the_cause_chain_names_every_source_once(#[case] texts: &[&'static str], #[case] want: &str) {
        assert_eq!(cause_chain(&layers(texts)), want);
    }
}
