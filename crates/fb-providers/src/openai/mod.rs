//! OpenAI chat-completions provider (`openai`). Streaming is a single-shot
//! wrapper over `complete`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use fb_sdk::{
    CompletionRequest, CompletionResponse, Error, Model, Plugin, ProviderPlugin, Result,
    StreamEvent, StreamEventType, StreamResponse, ToolCall, Usage,
};
use futures::StreamExt;
use futures::stream;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::util::{http_err, lock, not_initialised, null_default, str_field};

const BASE_URL: &str = "https://api.openai.com/v1";
const TIMEOUT: Duration = Duration::from_secs(120);

struct State {
    api_key: String,
    client: reqwest::Client,
}

/// The `openai` provider.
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
            .ok_or_else(|| not_initialised("openai"))
    }
}

#[async_trait]
impl Plugin for Provider {
    fn name(&self) -> &str {
        "openai"
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    async fn init(&self, config: Map<String, Value>) -> Result<()> {
        let key = match str_field(&config, "api_key") {
            Some(k) if !k.is_empty() => k.to_owned(),
            _ => return Err(Error::Config("openai: api_key is required".into())),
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
        let m = |id: &str, name: &str, max_in: i64, max_out: i64, vision: bool| Model {
            id: id.into(),
            name: name.into(),
            max_input_tokens: max_in,
            max_output_tokens: max_out,
            supports_tools: true,
            supports_vision: vision,
        };
        vec![
            m("gpt-4.1", "GPT-4.1", 1_047_576, 32768, true),
            m("gpt-4.1-mini", "GPT-4.1 Mini", 1_047_576, 16384, true),
            m("gpt-4.1-nano", "GPT-4.1 Nano", 1_047_576, 16384, false),
            m("o3", "o3", 200_000, 100_000, true),
        ]
    }

    async fn stream(&self, req: &CompletionRequest) -> Result<StreamResponse> {
        let resp = self.complete(req).await?;
        let mut events = Vec::new();
        if !resp.content.is_empty() {
            events.push(StreamEvent {
                event_type: StreamEventType::TextDelta,
                delta: resp.content,
                ..Default::default()
            });
        }
        for tc in resp.tool_calls {
            events.push(StreamEvent {
                event_type: StreamEventType::ToolCall,
                tool_call: Some(tc),
                ..Default::default()
            });
        }
        events.push(StreamEvent {
            event_type: StreamEventType::Done,
            usage: Some(resp.usage),
            ..Default::default()
        });
        Ok(StreamResponse::new(stream::iter(events).boxed()))
    }

    async fn complete(&self, req: &CompletionRequest) -> Result<CompletionResponse> {
        let st = self.state()?;
        let body = serde_json::to_vec(&build_request(req))
            .map_err(|e| Error::wrap("marshal request", e))?;
        let bearer = HeaderValue::from_str(&format!("Bearer {}", st.api_key))
            .map_err(|e| Error::Credential(format!("invalid api key header: {e}")))?;
        let resp = st
            .client
            .post(format!("{}/chat/completions", self.base_url))
            .header(CONTENT_TYPE, "application/json")
            .header(AUTHORIZATION, bearer)
            .body(body)
            .send()
            .await
            .map_err(|e| http_err("api call", e))?;
        let status = resp.status();
        let resp_body = resp
            .bytes()
            .await
            .map_err(|e| http_err("read response", e))?;
        if status.as_u16() != 200 {
            return Err(Error::Http {
                context: format!(
                    "openai API error (HTTP {}): {}",
                    status.as_u16(),
                    String::from_utf8_lossy(&resp_body)
                ),
                source: None,
            });
        }
        let parsed: ApiResponse =
            serde_json::from_slice(&resp_body).map_err(|e| Error::wrap("parse response", e))?;
        convert_response(parsed)
    }
}

#[derive(Debug, Serialize)]
struct ApiRequest {
    model: String,
    messages: Vec<ApiMessage>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<ApiTool>,
    #[serde(rename = "max_completion_tokens", skip_serializing_if = "is_zero")]
    max_tokens: i64,
}

fn is_zero(v: &i64) -> bool {
    *v == 0
}

#[derive(Debug, Serialize)]
struct ApiMessage {
    role: String,
    content: String,
}

#[derive(Debug, Serialize)]
struct ApiTool {
    #[serde(rename = "type")]
    kind: &'static str,
    function: ApiFunction,
}

#[derive(Debug, Serialize)]
struct ApiFunction {
    name: String,
    description: String,
    parameters: Map<String, Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ApiResponse {
    #[serde(deserialize_with = "null_default")]
    choices: Vec<Choice>,
    #[serde(deserialize_with = "null_default")]
    usage: ApiUsage,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Choice {
    #[serde(deserialize_with = "null_default")]
    message: ApiResponseMessage,
    #[serde(deserialize_with = "null_default")]
    finish_reason: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ApiResponseMessage {
    #[serde(deserialize_with = "null_default")]
    content: String,
    #[serde(deserialize_with = "null_default")]
    tool_calls: Vec<ApiToolCall>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ApiToolCall {
    #[serde(deserialize_with = "null_default")]
    id: String,
    #[serde(deserialize_with = "null_default")]
    function: ApiToolFunction,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ApiToolFunction {
    #[serde(deserialize_with = "null_default")]
    name: String,
    #[serde(deserialize_with = "null_default")]
    arguments: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ApiUsage {
    #[serde(deserialize_with = "null_default")]
    prompt_tokens: i64,
    #[serde(deserialize_with = "null_default")]
    completion_tokens: i64,
    #[serde(deserialize_with = "null_default")]
    total_tokens: i64,
}

fn build_request(req: &CompletionRequest) -> ApiRequest {
    let mut messages = Vec::with_capacity(req.messages.len() + 1);
    if !req.system_prompt.is_empty() {
        messages.push(ApiMessage {
            role: "system".into(),
            content: req.system_prompt.clone(),
        });
    }
    for m in &req.messages {
        let mut content = m.content.clone();
        for tr in &m.tool_results {
            content.push_str(&tr.content);
            content.push('\n');
        }
        messages.push(ApiMessage {
            role: m.role.clone(),
            content,
        });
    }
    ApiRequest {
        model: if req.model.is_empty() {
            "gpt-4.1".into()
        } else {
            req.model.clone()
        },
        messages,
        tools: req
            .tools
            .iter()
            .map(|t| ApiTool {
                kind: "function",
                function: ApiFunction {
                    name: t.name.clone(),
                    description: t.description.clone(),
                    parameters: t.input_schema.clone(),
                },
            })
            .collect(),
        max_tokens: req.max_tokens,
    }
}

fn convert_response(resp: ApiResponse) -> Result<CompletionResponse> {
    let Some(choice) = resp.choices.into_iter().next() else {
        return Ok(CompletionResponse {
            stop_reason: "error".into(),
            ..Default::default()
        });
    };
    let tool_calls = choice
        .message
        .tool_calls
        .into_iter()
        .map(|tc| {
            let input = serde_json::from_str(&tc.function.arguments).map_err(|e| {
                Error::wrap(
                    format!("parse arguments of tool call {:?}", tc.function.name),
                    e,
                )
            })?;
            Ok(ToolCall {
                id: tc.id,
                name: tc.function.name,
                input,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(CompletionResponse {
        content: choice.message.content,
        tool_calls,
        stop_reason: choice.finish_reason,
        usage: Usage {
            input_tokens: resp.usage.prompt_tokens,
            output_tokens: resp.usage.completion_tokens,
            total_tokens: resp.usage.total_tokens,
        },
    })
}

#[cfg(test)]
mod tests;
