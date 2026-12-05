//! Management tools for ForgeBox agents (spec 5.0.0): call the gateway's
//! `/api/v1/agents` API with the per-task `FORGEBOX_API_TOKEN`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use reqwest::Method;
use serde::Deserialize;
use serde_json::value::RawValue;
use tracing::warn;

use super::{CancellationToken, Tool, ToolError, ToolResult, parse_input};

/// Client for the gateway API, configured from the environment.
pub(crate) struct ApiClient {
    base_url: String,
    token: String,
    client: reqwest::Client,
}

/// Gateway response: body text and HTTP status.
pub(crate) struct ApiResponse {
    pub body: String,
    pub status: u16,
}

/// Gateway location and credentials.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApiConfig {
    /// Gateway base URL (`FORGEBOX_API_URL`).
    pub url: String,
    /// Per-task bearer token (`FORGEBOX_API_TOKEN`).
    pub token: String,
}

impl ApiConfig {
    /// Reads `FORGEBOX_API_URL` and `FORGEBOX_API_TOKEN` (unset means empty).
    pub fn from_env() -> Self {
        Self {
            url: std::env::var("FORGEBOX_API_URL").unwrap_or_default(),
            token: std::env::var("FORGEBOX_API_TOKEN").unwrap_or_default(),
        }
    }
}

impl ApiClient {
    /// Builds a client from `config`, or from the environment when `None`; the error text
    /// is shown to the LLM.
    pub(crate) fn new(config: Option<&ApiConfig>) -> Result<Self, String> {
        let ApiConfig { url: base, token } = config.cloned().unwrap_or_else(ApiConfig::from_env);
        if base.is_empty() || token.is_empty() {
            return Err("FORGEBOX_API_URL and FORGEBOX_API_TOKEN must be set".to_string());
        }
        Ok(Self {
            base_url: base.trim_end_matches('/').to_string(),
            token,
            client: super::http::client(None)?,
        })
    }

    /// Sends a request; `body` is an already-serialized JSON document. The error text is
    /// shown to the LLM and never includes the URL or the token.
    pub(crate) async fn call(
        &self,
        ctx: &CancellationToken,
        method: Method,
        path: &str,
        body: Option<String>,
    ) -> Result<ApiResponse, String> {
        let transport = |method: &Method| format!("api call {method} {path}: transport error");
        let url = format!("{}{path}", self.base_url);
        let mut request = self
            .client
            .request(method.clone(), &url)
            .bearer_auth(&self.token);
        if let Some(body) = body {
            request = request
                .header("Content-Type", "application/json")
                .body(body);
        }
        let request = request.build().map_err(|err| {
            let reason = sanitize(err);
            warn!(error = %reason, "failed to build gateway request");
            format!("build request: {reason}")
        })?;

        let mut response = tokio::select! {
            res = self.client.execute(request) => res.map_err(|err| {
                warn!(error = %sanitize(err), "gateway transport error");
                transport(&method)
            })?,
            () = ctx.cancelled() => return Err(transport(&method)),
        };
        let status = response.status().as_u16();

        let mut bytes: Vec<u8> = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => bytes.extend_from_slice(&chunk),
                Ok(None) => break,
                Err(err) => {
                    warn!(error = %sanitize(err), "failed to read gateway response body");
                    break;
                }
            }
        }
        Ok(ApiResponse {
            body: String::from_utf8_lossy(&bytes).into_owned(),
            status,
        })
    }
}

fn sanitize(err: reqwest::Error) -> String {
    err.without_url().to_string()
}

/// Maps a gateway response to a tool result: HTTP >= 400 is an error carrying the raw body.
pub(crate) fn passthrough(response: ApiResponse) -> ToolResult {
    if response.status >= 400 {
        ToolResult::error(response.body)
    } else {
        ToolResult::ok(response.body)
    }
}

/// Removes insignificant whitespace from a JSON document (like `json.Compact`).
fn compact_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut in_string, mut escaped) = (false, false);
    for c in text.chars() {
        if in_string {
            out.push(c);
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_string = false,
                _ => {}
            }
        } else if c == '"' {
            in_string = true;
            out.push(c);
        } else if !c.is_ascii_whitespace() {
            out.push(c);
        }
    }
    out
}

macro_rules! simple_call {
    ($cfg:expr, $ctx:expr, $method:expr, $path:expr, $body:expr) => {{
        let client = match ApiClient::new($cfg.as_ref()) {
            Ok(client) => client,
            Err(msg) => return Ok(ToolResult::error(msg)),
        };
        match client.call($ctx, $method, $path, $body).await {
            Ok(response) => response,
            Err(msg) => return Ok(ToolResult::error(msg)),
        }
    }};
}

pub(crate) use simple_call;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct IdArgs {
    id: String,
}

/// Parses `{"id": "..."}`, mapping any failure to the "missing required field" result.
fn require_id(input: &[u8]) -> Option<String> {
    match parse_input::<IdArgs>(input) {
        Ok(args) if !args.id.is_empty() => Some(args.id),
        _ => None,
    }
}

/// Returns the agents visible to the calling user.
#[derive(Debug, Default, Clone)]
pub struct ListAgentsTool {
    /// Gateway settings; the environment is used when `None`.
    pub config: Option<ApiConfig>,
}

#[async_trait]
impl Tool for ListAgentsTool {
    fn name(&self) -> &str {
        "list_agents"
    }

    async fn execute(
        &self,
        ctx: &CancellationToken,
        _input: &[u8],
    ) -> Result<ToolResult, ToolError> {
        let response = simple_call!(self.config, ctx, Method::GET, "/api/v1/agents", None);
        Ok(passthrough(response))
    }
}

/// Returns one agent by id.
#[derive(Debug, Default, Clone)]
pub struct GetAgentTool {
    /// Gateway settings; the environment is used when `None`.
    pub config: Option<ApiConfig>,
}

#[async_trait]
impl Tool for GetAgentTool {
    fn name(&self) -> &str {
        "get_agent"
    }

    async fn execute(
        &self,
        ctx: &CancellationToken,
        input: &[u8],
    ) -> Result<ToolResult, ToolError> {
        let Some(id) = require_id(input) else {
            return Ok(ToolResult::error("missing required field: id"));
        };
        let path = format!("/api/v1/agents/{id}");
        let response = simple_call!(self.config, ctx, Method::GET, &path, None);
        Ok(passthrough(response))
    }
}

/// Creates a new agent; the input is forwarded to the gateway verbatim.
#[derive(Debug, Default, Clone)]
pub struct CreateAgentTool {
    /// Gateway settings; the environment is used when `None`.
    pub config: Option<ApiConfig>,
}

#[async_trait]
impl Tool for CreateAgentTool {
    fn name(&self) -> &str {
        "create_agent"
    }

    async fn execute(
        &self,
        ctx: &CancellationToken,
        input: &[u8],
    ) -> Result<ToolResult, ToolError> {
        let client = match ApiClient::new(self.config.as_ref()) {
            Ok(client) => client,
            Err(msg) => return Ok(ToolResult::error(msg)),
        };
        let text = String::from_utf8_lossy(input);
        let body = if text.trim().is_empty() {
            "null".to_string()
        } else {
            match serde_json::from_str::<&RawValue>(&text) {
                Ok(raw) => compact_json(raw.get()),
                Err(err) => return Ok(ToolResult::error(format!("marshal body: {err}"))),
            }
        };
        match client
            .call(ctx, Method::POST, "/api/v1/agents", Some(body))
            .await
        {
            Ok(response) => Ok(passthrough(response)),
            Err(msg) => Ok(ToolResult::error(msg)),
        }
    }
}

/// Updates an existing agent; the id is taken from the input and removed from the body.
#[derive(Debug, Default, Clone)]
pub struct UpdateAgentTool {
    /// Gateway settings; the environment is used when `None`.
    pub config: Option<ApiConfig>,
}

#[async_trait]
impl Tool for UpdateAgentTool {
    fn name(&self) -> &str {
        "update_agent"
    }

    async fn execute(
        &self,
        ctx: &CancellationToken,
        input: &[u8],
    ) -> Result<ToolResult, ToolError> {
        let args: Option<BTreeMap<String, Box<RawValue>>> = match serde_json::from_slice(input) {
            Ok(args) => args,
            Err(err) => return Ok(ToolResult::error(format!("invalid input: {err}"))),
        };
        let mut args = args.unwrap_or_default();
        let missing = || ToolResult::error("missing required field: id");
        let Some(id_raw) = args.remove("id") else {
            return Ok(missing());
        };
        let id = match serde_json::from_str::<String>(id_raw.get()) {
            Ok(id) if !id.is_empty() => id,
            _ => return Ok(missing()),
        };
        let body = format!(
            "{{{}}}",
            args.iter()
                .map(|(k, v)| format!(
                    "{}:{}",
                    serde_json::Value::String(k.clone()),
                    compact_json(v.get())
                ))
                .collect::<Vec<_>>()
                .join(",")
        );
        let path = format!("/api/v1/agents/{id}");
        let response = simple_call!(self.config, ctx, Method::PUT, &path, Some(body));
        Ok(passthrough(response))
    }
}

/// Permanently deletes an agent; success returns `{"deleted":true,"id":"<id>"}`.
#[derive(Debug, Default, Clone)]
pub struct DeleteAgentTool {
    /// Gateway settings; the environment is used when `None`.
    pub config: Option<ApiConfig>,
}

#[async_trait]
impl Tool for DeleteAgentTool {
    fn name(&self) -> &str {
        "delete_agent"
    }

    async fn execute(
        &self,
        ctx: &CancellationToken,
        input: &[u8],
    ) -> Result<ToolResult, ToolError> {
        let Some(id) = require_id(input) else {
            return Ok(ToolResult::error("missing required field: id"));
        };
        let path = format!("/api/v1/agents/{id}");
        let response = simple_call!(self.config, ctx, Method::DELETE, &path, None);
        if response.status >= 400 {
            return Ok(ToolResult::error(response.body));
        }
        let out = serde_json::json!({"deleted": true, "id": id});
        Ok(ToolResult::ok(out.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{body_json_string, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn cfg(server: &MockServer) -> Option<ApiConfig> {
        Some(ApiConfig {
            url: server.uri(),
            token: "fbtask_test".to_string(),
        })
    }

    async fn exec<T: Tool>(tool: &T, input: &str) -> ToolResult {
        tool.execute(&CancellationToken::new(), input.as_bytes())
            .await
            .expect("execute")
    }

    #[test]
    fn names() {
        assert_eq!(ListAgentsTool::default().name(), "list_agents");
        assert_eq!(GetAgentTool::default().name(), "get_agent");
        assert_eq!(CreateAgentTool::default().name(), "create_agent");
        assert_eq!(UpdateAgentTool::default().name(), "update_agent");
        assert_eq!(DeleteAgentTool::default().name(), "delete_agent");
    }

    #[test]
    fn compact_json_cases() {
        let cases = [
            (r#"{ "a" : 1,  "b": "x y" }"#, r#"{"a":1,"b":"x y"}"#),
            (r#"{"s":"a\" b"}"#, r#"{"s":"a\" b"}"#),
            ("[1,\n 2]", "[1,2]"),
        ];
        for (input, want) in cases {
            assert_eq!(compact_json(input), want);
        }
    }

    #[tokio::test]
    async fn list_agents_happy_path() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/agents"))
            .and(header("authorization", "Bearer fbtask_test"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(r#"[{"id":"a-1","name":"Helper"}]"#),
            )
            .mount(&server)
            .await;
        let res = exec(
            &ListAgentsTool {
                config: cfg(&server),
            },
            "{}",
        )
        .await;
        assert!(!res.is_error);
        assert!(res.content.contains(r#""id":"a-1""#));
    }

    #[tokio::test]
    async fn missing_config_is_error() {
        let tool = ListAgentsTool {
            config: Some(ApiConfig::default()),
        };
        let res = exec(&tool, "{}").await;
        assert!(res.is_error);
        assert_eq!(
            res.content,
            "FORGEBOX_API_URL and FORGEBOX_API_TOKEN must be set"
        );
    }

    #[tokio::test]
    async fn gateway_error_carries_body() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(401).set_body_string(r#"{"error":"invalid token"}"#),
            )
            .mount(&server)
            .await;
        let res = exec(
            &ListAgentsTool {
                config: cfg(&server),
            },
            "{}",
        )
        .await;
        assert!(res.is_error);
        assert!(res.content.contains("invalid token"));
    }

    #[tokio::test]
    async fn transport_error_hides_url() {
        let tool = ListAgentsTool {
            config: Some(ApiConfig {
                url: "http://127.0.0.1:1".to_string(),
                token: "secret".to_string(),
            }),
        };
        let res = exec(&tool, "{}").await;
        assert!(res.is_error);
        assert_eq!(res.content, "api call GET /api/v1/agents: transport error");
    }

    #[tokio::test]
    async fn get_agent_cases() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/agents/a-42"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(r#"{"id":"a-42","name":"Helper"}"#),
            )
            .mount(&server)
            .await;
        let tool = GetAgentTool {
            config: cfg(&server),
        };
        let res = exec(&tool, r#"{"id":"a-42"}"#).await;
        assert!(!res.is_error);
        assert!(res.content.contains(r#""a-42""#));
        for input in ["{}", "null", r#"{"id":5}"#, "not json"] {
            let res = exec(&tool, input).await;
            assert!(res.is_error, "{input}");
            assert_eq!(res.content, "missing required field: id", "{input}");
        }
    }

    #[tokio::test]
    async fn create_agent_forwards_compacted_input() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/agents"))
            .and(body_json_string(
                r#"{"name":"My Agent","sharing":"personal"}"#,
            ))
            .respond_with(
                ResponseTemplate::new(201).set_body_string(r#"{"id":"a-99","name":"My Agent"}"#),
            )
            .mount(&server)
            .await;
        let tool = CreateAgentTool {
            config: cfg(&server),
        };
        let res = exec(&tool, r#"{ "name": "My Agent", "sharing": "personal" }"#).await;
        assert!(!res.is_error);
        assert!(res.content.contains(r#""a-99""#));
        let res = exec(&tool, "{bad").await;
        assert!(res.is_error);
        assert!(res.content.starts_with("marshal body: "));
    }

    #[tokio::test]
    async fn update_agent_strips_id_from_body() {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path("/api/v1/agents/a-7"))
            .and(body_json_string(r#"{"name":"Renamed"}"#))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(r#"{"id":"a-7","name":"Renamed"}"#),
            )
            .mount(&server)
            .await;
        let tool = UpdateAgentTool {
            config: cfg(&server),
        };
        let res = exec(&tool, r#"{"id":"a-7","name":"Renamed"}"#).await;
        assert!(!res.is_error);
        assert!(res.content.contains("Renamed"));
        let res = exec(&tool, r#"{"name":"X"}"#).await;
        assert!(res.is_error);
        assert_eq!(res.content, "missing required field: id");
        let res = exec(&tool, r#"{"id":""}"#).await;
        assert!(res.is_error);
        let res = exec(&tool, "[1]").await;
        assert!(res.is_error);
        assert!(res.content.starts_with("invalid input: "));
    }

    #[tokio::test]
    async fn delete_agent_synthesizes_confirmation() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/api/v1/agents/a-13"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        let tool = DeleteAgentTool {
            config: cfg(&server),
        };
        let res = exec(&tool, r#"{"id":"a-13"}"#).await;
        assert!(!res.is_error);
        assert_eq!(res.content, r#"{"deleted":true,"id":"a-13"}"#);
        let res = exec(&tool, "{}").await;
        assert!(res.is_error);
    }
}
