//! Config decoding for the anthropic-subscription provider.

use fb_sdk::llmbase::auth::resolve_secret;
use fb_sdk::{Error, Result};
use serde_json::{Map, Value};

use crate::util::{str_field, timeout_ms};

/// Decoded configuration of the anthropic-subscription provider.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// Resolved OAuth token (`sk-ant-oat...`).
    pub token: String,
    /// Request timeout in milliseconds; 0 selects the default.
    pub timeout_ms: i64,
}

impl Config {
    /// Decodes the generic config map. `base_url` is rejected: OAuth is bound
    /// to api.anthropic.com.
    pub async fn from_map(raw: &Map<String, Value>) -> Result<Self> {
        if str_field(raw, "base_url").is_some_and(|v| !v.is_empty()) {
            return Err(Error::Config(
                "base_url is not supported for anthropic-subscription (OAuth is bound to api.anthropic.com)"
                    .into(),
            ));
        }
        let mut cfg = Self {
            token: str_field(raw, "token").unwrap_or_default().to_owned(),
            timeout_ms: timeout_ms(raw),
        };
        if cfg.token.is_empty() {
            return Err(Error::Config("token is required".into()));
        }
        cfg.token = resolve_secret(&cfg.token)
            .await
            .map_err(|e| Error::Credential(format!("resolve token: {e}")))?;

        if !cfg.token.starts_with("sk-ant-oat") {
            if cfg.token.starts_with("sk-ant-api-") {
                return Err(Error::Config(
                    "this looks like an anthropic-api key; use the anthropic-api provider instead"
                        .into(),
                ));
            }
            return Err(Error::Config("token must start with sk-ant-oat".into()));
        }
        Ok(cfg)
    }
}
