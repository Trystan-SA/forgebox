//! The Claude Max subscription provider (`anthropic-subscription`) using
//! OAuth setup tokens (`sk-ant-oat01-*`). It makes plain HTTPS calls to
//! api.anthropic.com; it does not shell out to a CLI or read credential files.

mod config;
mod gate;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fb_sdk::llmbase::auth::OAuthAuth;
use fb_sdk::{
    CompletionRequest, CompletionResponse, Model, Plugin, ProviderPlugin, Result, StreamResponse,
};
use serde_json::{Map, Value};

pub use config::Config;
pub use gate::gate;

use crate::anthropic::base::{self, OAUTH_BETAS};
use crate::anthropic::models;
use crate::util::{lock, millis, not_initialised};

/// The `anthropic-subscription` provider.
#[derive(Default)]
pub struct Provider {
    inner: Mutex<Option<Arc<base::Provider>>>,
}

impl Provider {
    /// Creates an unconfigured provider; call `init` before use.
    pub fn new() -> Self {
        Self::default()
    }

    fn base(&self) -> Result<Arc<base::Provider>> {
        lock(&self.inner)
            .clone()
            .ok_or_else(|| not_initialised("anthropic-subscription"))
    }
}

/// `base_url` is empty in production; tests point it at a mock server.
fn build_base(cfg: Config, base_url: &str) -> Result<base::Provider> {
    let auth = OAuthAuth::new(cfg.token, "sk-ant-oat");
    auth.validate()?;
    let mut opts = base::Options::new(Arc::new(auth));
    opts.betas = OAUTH_BETAS.iter().map(|s| (*s).to_owned()).collect();
    opts.base_url = base_url.to_owned();
    opts.timeout = millis(cfg.timeout_ms);
    opts.gate_request = Some(Arc::new(gate));
    base::Provider::new(opts)
}

#[async_trait]
impl Plugin for Provider {
    fn name(&self) -> &str {
        "anthropic-subscription"
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    async fn init(&self, config: Map<String, Value>) -> Result<()> {
        let cfg = Config::from_map(&config).await?;
        *lock(&self.inner) = Some(Arc::new(build_base(cfg, "")?));
        Ok(())
    }

    async fn shutdown(&self) -> Result<()> {
        Ok(())
    }
}

#[async_trait]
impl ProviderPlugin for Provider {
    fn models(&self) -> Vec<Model> {
        models::models()
    }

    async fn stream(&self, req: &CompletionRequest) -> Result<StreamResponse> {
        self.base()?.stream(req).await
    }

    async fn complete(&self, req: &CompletionRequest) -> Result<CompletionResponse> {
        self.base()?.complete(req).await
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn cfg(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    #[tokio::test]
    async fn init_validates() {
        let valid = format!("sk-ant-oat01-{}", "x".repeat(80));
        let cases = [
            ("missing token", json!({}), "token"),
            (
                "api key rejected",
                json!({"token": "sk-ant-api-abc"}),
                "anthropic-api provider",
            ),
            (
                "unknown prefix",
                json!({"token": "zzz"}),
                "token must start with sk-ant-oat",
            ),
            (
                "base_url rejected",
                json!({"token": valid, "base_url": "http://x"}),
                "base_url is not supported",
            ),
            ("valid token", json!({"token": valid}), ""),
            (
                "empty base_url ignored",
                json!({"token": valid, "base_url": ""}),
                "",
            ),
        ];
        for (name, c, want_err) in cases {
            let p = Provider::new();
            let res = p.init(cfg(c)).await;
            if want_err.is_empty() {
                res.unwrap_or_else(|e| panic!("{name}: {e}"));
                assert_eq!(p.name(), "anthropic-subscription");
                assert!(!p.models().is_empty());
            } else {
                let err = res.unwrap_err();
                assert!(err.to_string().contains(want_err), "{name}: {err}");
            }
        }
    }

    #[tokio::test]
    async fn sends_oauth_headers_and_gated_body() {
        let srv = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/messages"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(r#"{"content":[{"type":"text","text":"ok"}],"usage":{}}"#),
            )
            .mount(&srv)
            .await;
        let cfg = Config {
            token: "sk-ant-oat01-abc".into(),
            timeout_ms: 2000,
        };
        let p = build_base(cfg, &srv.uri()).unwrap();
        let req = CompletionRequest {
            messages: vec![fb_sdk::Message {
                role: "user".into(),
                content: "hi".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        p.complete(&req).await.unwrap();
        let reqs = srv.received_requests().await.unwrap();
        let h = &reqs[0].headers;
        assert_eq!(h.get("authorization").unwrap(), "Bearer sk-ant-oat01-abc");
        assert!(h.get("x-api-key").is_none());
        assert_eq!(h.get("anthropic-version").unwrap(), "2023-06-01");
        assert_eq!(
            h.get("anthropic-beta").unwrap(),
            "claude-code-20250219, oauth-2025-04-20, fine-grained-tool-streaming-2025-05-14, interleaved-thinking-2025-05-14"
        );
    }

    #[tokio::test]
    async fn uninitialised_errors() {
        let err = Provider::new()
            .stream(&CompletionRequest::default())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("not initialised"));
    }
}
