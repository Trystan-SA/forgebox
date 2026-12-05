//! Config decoding for the anthropic-api provider.

use fb_sdk::llmbase::auth::resolve_secret;
use fb_sdk::{Error, Result};
use serde_json::{Map, Value};

use crate::util::{str_field, timeout_ms};

/// Decoded configuration of the anthropic-api provider.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// Resolved API key (`sk-ant-api-...`).
    pub api_key: String,
    /// Optional base URL override.
    pub base_url: String,
    /// Request timeout in milliseconds; 0 selects the default.
    pub timeout_ms: i64,
}

impl Config {
    /// Decodes the generic config map the registry passes. The API key goes
    /// through secret-ref resolution before validation.
    pub async fn from_map(raw: &Map<String, Value>) -> Result<Self> {
        let mut cfg = Self {
            api_key: str_field(raw, "api_key").unwrap_or_default().to_owned(),
            base_url: str_field(raw, "base_url").unwrap_or_default().to_owned(),
            timeout_ms: timeout_ms(raw),
        };
        if cfg.api_key.is_empty() {
            return Err(Error::Config("api_key is required".into()));
        }
        cfg.api_key = resolve_secret(&cfg.api_key)
            .await
            .map_err(|e| Error::Credential(format!("resolve api_key: {e}")))?;

        if !cfg.api_key.starts_with("sk-ant-api-") {
            if cfg.api_key.starts_with("sk-ant-oat") {
                return Err(Error::Config(
                    "this looks like an anthropic-subscription OAuth token; use the anthropic-subscription provider instead"
                        .into(),
                ));
            }
            return Err(Error::Config("api_key must start with sk-ant-api-".into()));
        }
        Ok(cfg)
    }
}
