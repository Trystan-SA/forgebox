//! The pay-per-use Anthropic API-key provider (`anthropic-api`).

mod config;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fb_sdk::llmbase::auth::ApiKeyAuth;
use fb_sdk::{
    CompletionRequest, CompletionResponse, Model, Plugin, ProviderPlugin, Result, StreamResponse,
};
use serde_json::{Map, Value};

pub use config::Config;

use crate::anthropic::base::{self, API_KEY_BETAS};
use crate::anthropic::models;
use crate::util::{lock, millis, not_initialised};

/// The `anthropic-api` provider.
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
            .ok_or_else(|| not_initialised("anthropic-api"))
    }
}

#[async_trait]
impl Plugin for Provider {
    fn name(&self) -> &str {
        "anthropic-api"
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    async fn init(&self, config: Map<String, Value>) -> Result<()> {
        let cfg = Config::from_map(&config).await?;
        let mut opts = base::Options::new(Arc::new(ApiKeyAuth::new("x-api-key", cfg.api_key)));
        opts.betas = API_KEY_BETAS.iter().map(|s| (*s).to_owned()).collect();
        opts.base_url = cfg.base_url;
        opts.timeout = millis(cfg.timeout_ms);
        *lock(&self.inner) = Some(Arc::new(base::Provider::new(opts)?));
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
    use fb_sdk::ErrorKind;
    use serde_json::json;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn cfg(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    #[tokio::test]
    async fn init_validates() {
        let cases = [
            ("missing key", json!({}), "api_key"),
            ("empty key", json!({"api_key": ""}), "api_key"),
            (
                "oauth token rejected",
                json!({"api_key": "sk-ant-oat01-abc"}),
                "anthropic-subscription",
            ),
            (
                "wrong prefix",
                json!({"api_key": "nope"}),
                "must start with sk-ant-api-",
            ),
            ("valid key", json!({"api_key": "sk-ant-api-abc"}), ""),
        ];
        for (name, c, want_err) in cases {
            let p = Provider::new();
            let res = p.init(cfg(c)).await;
            if want_err.is_empty() {
                res.unwrap_or_else(|e| panic!("{name}: {e}"));
            } else {
                let err = res.unwrap_err();
                assert!(err.to_string().contains(want_err), "{name}: {err}");
            }
        }
    }

    #[tokio::test]
    async fn name_and_models() {
        let p = Provider::new();
        p.init(cfg(json!({"api_key": "sk-ant-api-abc"})))
            .await
            .unwrap();
        assert_eq!(p.name(), "anthropic-api");
        assert!(!p.models().is_empty());
    }

    #[tokio::test]
    async fn config_decoding() {
        let c = Config::from_map(&cfg(json!({
            "api_key": "sk-ant-api-abc", "base_url": "http://x", "timeout_ms": 1500
        })))
        .await
        .unwrap();
        assert_eq!(
            c,
            Config {
                api_key: "sk-ant-api-abc".into(),
                base_url: "http://x".into(),
                timeout_ms: 1500,
            }
        );
        let err = Config::from_map(&cfg(json!({"api_key": "env://FB_PROVIDERS_UNSET_VAR_XYZ"})))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("resolve api_key"));
    }

    #[tokio::test]
    async fn uninitialised_errors() {
        let err = Provider::new()
            .complete(&CompletionRequest::default())
            .await
            .unwrap_err();
        assert_eq!(err.kind(), None);
        assert!(err.to_string().contains("not initialised"));
    }

    #[tokio::test]
    async fn sends_api_key_and_betas() {
        let srv = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/messages"))
            .and(header("x-api-key", "sk-ant-api-abc"))
            .and(header("anthropic-version", "2023-06-01"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(r#"{"content":[{"type":"text","text":"yo"}],"usage":{}}"#),
            )
            .expect(1)
            .mount(&srv)
            .await;
        let p = Provider::new();
        p.init(cfg(json!({
            "api_key": "sk-ant-api-abc", "base_url": srv.uri(), "timeout_ms": 2000
        })))
        .await
        .unwrap();
        let resp = p
            .complete(&CompletionRequest {
                messages: vec![fb_sdk::Message {
                    role: "user".into(),
                    content: "hi".into(),
                    ..Default::default()
                }],
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(resp.content, "yo");
        let reqs = srv.received_requests().await.unwrap();
        assert_eq!(
            reqs[0].headers.get("anthropic-beta").unwrap(),
            "fine-grained-tool-streaming-2025-05-14, interleaved-thinking-2025-05-14"
        );
        assert!(reqs[0].headers.get("authorization").is_none());
    }

    #[tokio::test]
    async fn auth_failure_is_classified() {
        let srv = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&srv)
            .await;
        let p = Provider::new();
        p.init(cfg(
            json!({"api_key": "sk-ant-api-abc", "base_url": srv.uri()}),
        ))
        .await
        .unwrap();
        let err = p.complete(&CompletionRequest::default()).await.unwrap_err();
        assert_eq!(err.kind(), Some(ErrorKind::Auth));
    }
}
