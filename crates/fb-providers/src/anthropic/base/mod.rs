//! Shared Anthropic `/v1/messages` protocol used by the anthropic-api and
//! anthropic-subscription providers.

mod betas;
mod stream;
mod wire;

use std::sync::Arc;
use std::time::Duration;

use fb_sdk::llmbase::auth::Auth;
use fb_sdk::llmbase::{HttpOptions, HttpRunner, classify_http_error};
use fb_sdk::{
    CompletionRequest, CompletionResponse, Error, Result, StreamResponse, ToolCall, Usage,
};
use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use serde_json::{Map, Value, json};

pub use betas::{
    API_KEY_BETAS, BETA_CLAUDE_CODE, BETA_CONTEXT_1M, BETA_FINE_GRAINED_TOOL_STREAMING,
    BETA_INTERLEAVED_THINKING, BETA_OAUTH, OAUTH_BETAS, merge_beta_header, remove_betas,
};
pub use wire::{ContentBlock, Message, Request, Response, ResponseUsage, Tool};

use crate::util::with_context;

const DEFAULT_BASE_URL: &str = "https://api.anthropic.com/v1";
const API_VERSION: &str = "2023-06-01";
const DEFAULT_MODEL: &str = "claude-sonnet-4-6";
const DEFAULT_MAX_TOKENS: i64 = 4096;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// Hook called on the built request just before it is sent.
pub type GateFn = Arc<dyn Fn(&mut Request) + Send + Sync>;

/// Configuration of a base [`Provider`].
pub struct Options {
    /// Credential strategy (required).
    pub auth: Arc<dyn Auth>,
    /// Beta values merged into the `anthropic-beta` header.
    pub betas: Vec<String>,
    /// Base URL; empty selects `https://api.anthropic.com/v1`.
    pub base_url: String,
    /// Request timeout; zero selects 120s.
    pub timeout: Duration,
    /// Optional request hook (the subscription provider strips fields).
    pub gate_request: Option<GateFn>,
}

impl Options {
    /// Options with the given auth and every other field at its default.
    pub fn new(auth: Arc<dyn Auth>) -> Self {
        Self {
            auth,
            betas: Vec::new(),
            base_url: String::new(),
            timeout: Duration::ZERO,
            gate_request: None,
        }
    }
}

/// The Anthropic `/v1/messages` call shape. Concrete providers hold one and
/// add plugin metadata and the model list.
pub struct Provider {
    auth: Arc<dyn Auth>,
    betas: Vec<String>,
    base_url: String,
    gate: Option<GateFn>,
    runner: HttpRunner,
}

impl Provider {
    /// Builds a base provider.
    pub fn new(opts: Options) -> Result<Self> {
        let base_url = if opts.base_url.is_empty() {
            DEFAULT_BASE_URL.to_owned()
        } else {
            opts.base_url
        };
        let timeout = if opts.timeout.is_zero() {
            DEFAULT_TIMEOUT
        } else {
            opts.timeout
        };
        Ok(Self {
            auth: opts.auth,
            betas: opts.betas,
            base_url,
            gate: opts.gate_request,
            runner: HttpRunner::new(HttpOptions {
                timeout,
                ..Default::default()
            })?,
        })
    }

    /// Converts a completion request to the Anthropic wire format. System
    /// messages are dropped; `system_prompt` is hoisted to the top-level
    /// `system` key.
    pub fn build_request(&self, req: &CompletionRequest) -> Request {
        let model = if req.model.is_empty() {
            DEFAULT_MODEL.to_owned()
        } else {
            req.model.clone()
        };
        let max_tokens = if req.max_tokens == 0 {
            DEFAULT_MAX_TOKENS
        } else {
            req.max_tokens
        };
        let messages = req
            .messages
            .iter()
            .filter(|m| m.role != "system")
            .map(|m| Message {
                role: m.role.clone(),
                content: Value::String(m.content.clone()),
            })
            .collect();
        Request {
            model,
            messages,
            system: req.system_prompt.clone(),
            max_tokens,
            tools: build_tools(&req.tools),
            ..Default::default()
        }
    }

    /// Sends a non-streaming `/v1/messages` call.
    pub async fn complete(&self, req: &CompletionRequest) -> Result<CompletionResponse> {
        let mut api_req = self.build_request(req);
        if let Some(gate) = &self.gate {
            gate(&mut api_req);
        }
        let body = serde_json::to_vec(&api_req).map_err(|e| Error::wrap("marshal request", e))?;

        let resp = self
            .runner
            .do_post(&self.messages_url(), &self.headers()?, body)
            .await
            .map_err(|e| with_context("anthropic complete", e))?;
        let status = resp.status();
        let resp_body = resp
            .bytes()
            .await
            .map_err(|e| crate::util::http_err("read response", e))?;
        if let Some(err) = classify_http_error(status, &resp_body) {
            return Err(with_context("anthropic complete", err));
        }
        let parsed: Response =
            serde_json::from_slice(&resp_body).map_err(|e| Error::wrap("parse response", e))?;
        Ok(convert_response(parsed))
    }

    pub(crate) fn messages_url(&self) -> String {
        format!("{}/messages", self.base_url)
    }

    pub(crate) fn runner(&self) -> &HttpRunner {
        &self.runner
    }

    pub(crate) fn gate(&self) -> Option<&GateFn> {
        self.gate.as_ref()
    }

    pub(crate) fn headers(&self) -> Result<HeaderMap> {
        let mut h = HeaderMap::new();
        h.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        h.insert(
            HeaderName::from_static("anthropic-version"),
            HeaderValue::from_static(API_VERSION),
        );
        let betas: Vec<&str> = self.betas.iter().map(String::as_str).collect();
        let beta = merge_beta_header("", &betas);
        if !beta.is_empty() {
            let value = HeaderValue::from_str(&beta)
                .map_err(|e| Error::wrap("invalid anthropic-beta header", e))?;
            h.insert(HeaderName::from_static("anthropic-beta"), value);
        }
        self.auth.apply(&mut h)?;
        Ok(h)
    }

    pub(crate) fn stream_headers(&self) -> Result<HeaderMap> {
        let mut h = self.headers()?;
        h.insert(ACCEPT, HeaderValue::from_static("text/event-stream"));
        Ok(h)
    }

    /// Sends a streaming `/v1/messages` call.
    pub async fn stream(&self, req: &CompletionRequest) -> Result<StreamResponse> {
        stream::stream(self, req).await
    }
}

fn build_tools(tools: &[fb_sdk::ToolDef]) -> Vec<Tool> {
    tools
        .iter()
        .map(|t| {
            // Anthropic rejects tools without an object input_schema (HTTP
            // 400), so an empty schema gets a valid empty-object one.
            let schema = if t.input_schema.is_empty() {
                empty_object_schema()
            } else {
                t.input_schema.clone()
            };
            Tool {
                name: t.name.clone(),
                description: t.description.clone(),
                input_schema: schema,
            }
        })
        .collect()
}

pub(crate) fn empty_object_schema() -> Map<String, Value> {
    match json!({"type": "object", "properties": {}}) {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

pub(crate) fn convert_response(resp: Response) -> CompletionResponse {
    let mut content = String::new();
    let mut tool_calls = Vec::new();
    for c in resp.content {
        match c.kind.as_str() {
            "text" => content.push_str(&c.text),
            "tool_use" => tool_calls.push(ToolCall {
                id: c.id,
                name: c.name,
                input: c.input,
            }),
            _ => {}
        }
    }
    CompletionResponse {
        content,
        tool_calls,
        stop_reason: resp.stop_reason,
        usage: Usage {
            input_tokens: resp.usage.input_tokens,
            output_tokens: resp.usage.output_tokens,
            total_tokens: resp.usage.input_tokens + resp.usage.output_tokens,
        },
    }
}

#[cfg(test)]
mod tests;
