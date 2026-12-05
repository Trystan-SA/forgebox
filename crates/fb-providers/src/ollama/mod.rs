//! Ollama local provider (`ollama`). Streaming is a single-shot wrapper over
//! `complete`; tools are not sent.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use fb_sdk::{
    CompletionRequest, CompletionResponse, Error, Model, Plugin, ProviderPlugin, Result,
    StreamEvent, StreamEventType, StreamResponse,
};
use futures::StreamExt;
use futures::stream;
use reqwest::header::CONTENT_TYPE;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::util::{http_err, lock, not_initialised, null_default, str_field};

const DEFAULT_BASE_URL: &str = "http://localhost:11434";
const TIMEOUT: Duration = Duration::from_secs(300);

struct State {
    base_url: String,
    client: reqwest::Client,
}

/// The `ollama` provider.
#[derive(Default)]
pub struct Provider {
    state: Mutex<Option<Arc<State>>>,
}

impl Provider {
    /// Creates an unconfigured provider; call `init` before use.
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> Result<Arc<State>> {
        lock(&self.state)
            .clone()
            .ok_or_else(|| not_initialised("ollama"))
    }
}

#[async_trait]
impl Plugin for Provider {
    fn name(&self) -> &str {
        "ollama"
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    async fn init(&self, config: Map<String, Value>) -> Result<()> {
        let base_url = match str_field(&config, "base_url") {
            Some(u) if !u.is_empty() => u.to_owned(),
            _ => DEFAULT_BASE_URL.to_owned(),
        };
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .build()
            .map_err(|e| http_err("build http client", e))?;
        *lock(&self.state) = Some(Arc::new(State { base_url, client }));
        Ok(())
    }

    async fn shutdown(&self) -> Result<()> {
        Ok(())
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct GenerateResponse {
    #[serde(deserialize_with = "null_default")]
    response: String,
}

#[async_trait]
impl ProviderPlugin for Provider {
    fn models(&self) -> Vec<Model> {
        let m = |id: &str, name: &str, max_in: i64, tools: bool| Model {
            id: id.into(),
            name: name.into(),
            max_input_tokens: max_in,
            max_output_tokens: 4096,
            supports_tools: tools,
            supports_vision: false,
        };
        vec![
            m("llama3.3", "Llama 3.3 70B", 128_000, true),
            m("qwen3", "Qwen 3", 128_000, true),
            m("codestral", "Codestral", 32_000, false),
        ]
    }

    async fn stream(&self, req: &CompletionRequest) -> Result<StreamResponse> {
        let resp = self.complete(req).await?;
        let events = vec![
            StreamEvent {
                event_type: StreamEventType::TextDelta,
                delta: resp.content,
                ..Default::default()
            },
            StreamEvent {
                event_type: StreamEventType::Done,
                ..Default::default()
            },
        ];
        Ok(StreamResponse::new(stream::iter(events).boxed()))
    }

    async fn complete(&self, req: &CompletionRequest) -> Result<CompletionResponse> {
        let st = self.state()?;
        let model = if req.model.is_empty() {
            "llama3.3"
        } else {
            &req.model
        };
        let mut prompt = format!("{}\n", req.system_prompt);
        for m in &req.messages {
            prompt.push_str(&format!("{}: {}\n", m.role, m.content));
        }
        let body = serde_json::to_vec(&json!({
            "model": model,
            "prompt": prompt,
            "stream": false,
        }))
        .map_err(|e| Error::wrap("marshal", e))?;

        let resp = st
            .client
            .post(format!("{}/api/generate", st.base_url))
            .header(CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .map_err(|e| http_err("ollama call", e))?;
        let status = resp.status();
        let resp_body = resp
            .bytes()
            .await
            .map_err(|e| http_err("read response", e))?;
        if status.as_u16() != 200 {
            return Err(Error::Http {
                context: format!(
                    "ollama error (HTTP {}): {}",
                    status.as_u16(),
                    String::from_utf8_lossy(&resp_body)
                ),
                source: None,
            });
        }
        let parsed: GenerateResponse =
            serde_json::from_slice(&resp_body).map_err(|e| Error::wrap("parse response", e))?;
        Ok(CompletionResponse {
            content: parsed.response,
            stop_reason: "end_turn".into(),
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests;
