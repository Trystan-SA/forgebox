//! Legacy Anthropic provider (`anthropic`, API key only, no SSE parsing) and
//! the shared catalog and wire protocol used by the anthropic-api and
//! anthropic-subscription providers.

pub mod base;
pub mod models;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use fb_sdk::{
    CompletionRequest, CompletionResponse, Error, Model, Plugin, ProviderPlugin, Result,
    StreamEvent, StreamEventType, StreamResponse, ToolDef,
};
use futures::StreamExt;
use futures::stream;
use reqwest::header::{CONTENT_TYPE, HeaderValue};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::util::{http_err, lock, not_initialised, str_field};

const BASE_URL: &str = "https://api.anthropic.com/v1";
const TIMEOUT: Duration = Duration::from_secs(120);

struct State {
    api_key: String,
    client: reqwest::Client,
}

/// The `anthropic` provider: direct API-key calls without beta headers; its
/// stream is the whole response body as one text delta.
pub struct Provider {
    base_url: String,
    state: Mutex<Option<Arc<State>>>,
}

impl Default for Provider {
    fn default() -> Self {
        Self::new()
    }
}

impl Provider {
    /// Creates an unconfigured provider; call `init` before use.
    pub fn new() -> Self {
        Self::with_base_url(BASE_URL)
    }

    /// Like [`Provider::new`] with a custom API base URL (for tests).
    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            state: Mutex::new(None),
        }
    }

    fn state(&self) -> Result<Arc<State>> {
        lock(&self.state)
            .clone()
            .ok_or_else(|| not_initialised("anthropic"))
    }

    async fn send(&self, req: &CompletionRequest, stream: bool) -> Result<reqwest::Response> {
        let st = self.state()?;
        let mut api_req = build_request(req);
        api_req.stream = stream;
        let body = serde_json::to_vec(&api_req).map_err(|e| Error::wrap("marshal request", e))?;
        let key = HeaderValue::from_str(&st.api_key)
            .map_err(|e| Error::Credential(format!("invalid api key header: {e}")))?;
        st.client
            .post(format!("{}/messages", self.base_url))
            .header(CONTENT_TYPE, "application/json")
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .body(body)
            .send()
            .await
            .map_err(|e| http_err("api call", e))
    }
}

fn api_error(status: u16, body: &[u8]) -> Error {
    Error::Http {
        context: format!(
            "anthropic API error (HTTP {status}): {}",
            String::from_utf8_lossy(body)
        ),
        source: None,
    }
}

#[async_trait]
impl Plugin for Provider {
    fn name(&self) -> &str {
        "anthropic"
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    async fn init(&self, config: Map<String, Value>) -> Result<()> {
        let key = match str_field(&config, "api_key") {
            Some(k) if !k.is_empty() => k.to_owned(),
            _ => return Err(Error::Config("anthropic: api_key is required".into())),
        };
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .build()
            .map_err(|e| http_err("build http client", e))?;
        *lock(&self.state) = Some(Arc::new(State {
            api_key: key,
            client,
        }));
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
        let resp = self.send(req, true).await?;
        let status = resp.status();
        if status.as_u16() != 200 {
            let body = resp.bytes().await.unwrap_or_default();
            return Err(api_error(status.as_u16(), &body));
        }
        let events = stream::once(async move {
            match resp.bytes().await {
                Err(e) => vec![StreamEvent {
                    event_type: StreamEventType::Error,
                    error: Some(Arc::new(http_err("read response", e))),
                    ..Default::default()
                }],
                Ok(body) => vec![
                    StreamEvent {
                        event_type: StreamEventType::TextDelta,
                        delta: String::from_utf8_lossy(&body).into_owned(),
                        ..Default::default()
                    },
                    StreamEvent {
                        event_type: StreamEventType::Done,
                        ..Default::default()
                    },
                ],
            }
        })
        .flat_map(stream::iter)
        .boxed();
        Ok(StreamResponse::new(events))
    }

    async fn complete(&self, req: &CompletionRequest) -> Result<CompletionResponse> {
        let resp = self.send(req, false).await?;
        let status = resp.status();
        let body = resp
            .bytes()
            .await
            .map_err(|e| http_err("read response", e))?;
        if status.as_u16() != 200 {
            return Err(api_error(status.as_u16(), &body));
        }
        let parsed: base::Response =
            serde_json::from_slice(&body).map_err(|e| Error::wrap("parse response", e))?;
        Ok(base::convert_response(parsed))
    }
}

#[derive(Debug, Serialize)]
struct ApiRequest {
    model: String,
    messages: Vec<ApiMessage>,
    #[serde(skip_serializing_if = "String::is_empty")]
    system: String,
    max_tokens: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<ApiTool>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    stream: bool,
}

#[derive(Debug, Serialize)]
struct ApiMessage {
    role: String,
    content: String,
}

#[derive(Debug, Serialize)]
struct ApiTool {
    name: String,
    description: String,
    input_schema: Map<String, Value>,
}

fn build_request(req: &CompletionRequest) -> ApiRequest {
    let messages = req
        .messages
        .iter()
        .filter(|m| m.role != "system")
        .map(|m| {
            let mut content = m.content.clone();
            for tr in &m.tool_results {
                content.push_str(&tr.content);
                content.push('\n');
            }
            ApiMessage {
                role: m.role.clone(),
                content,
            }
        })
        .collect();
    ApiRequest {
        model: if req.model.is_empty() {
            "claude-sonnet-4-6".into()
        } else {
            req.model.clone()
        },
        messages,
        system: req.system_prompt.clone(),
        max_tokens: if req.max_tokens == 0 {
            4096
        } else {
            req.max_tokens
        },
        tools: req.tools.iter().map(api_tool).collect(),
        stream: false,
    }
}

fn api_tool(t: &ToolDef) -> ApiTool {
    ApiTool {
        name: t.name.clone(),
        description: t.description.clone(),
        input_schema: if t.input_schema.is_empty() {
            base::empty_object_schema()
        } else {
            t.input_schema.clone()
        },
    }
}

#[cfg(test)]
mod tests;
