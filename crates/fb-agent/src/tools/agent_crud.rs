use std::collections::BTreeMap;

use async_trait::async_trait;
use reqwest::Method;
use serde::Deserialize;
use serde_json::value::RawValue;
use tracing::warn;

use super::http::cause_chain;
use super::{CancellationToken, Tool, ToolError, ToolResult, parse_input};

pub(crate) struct ApiClient {
    base_url: String,
    token: String,
    client: reqwest::Client,
}

pub(crate) struct ApiResponse {
    pub body: String,
    pub status: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApiConfig {
    pub url: String,
    pub token: String,
}

impl ApiConfig {
    pub fn from_env() -> Self {
        Self {
            url: std::env::var("FORGEBOX_API_URL").unwrap_or_default(),
            token: std::env::var("FORGEBOX_API_TOKEN").unwrap_or_default(),
        }
    }
}

impl ApiClient {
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

    pub(crate) async fn call(
        &self,
        ctx: &CancellationToken,
        method: Method,
        path: &str,
        body: Option<String>,
    ) -> Result<ApiResponse, String> {
        let call = format!("api call {method} {path}");
        let url = format!("{}{path}", self.base_url);
        let mut request = self.client.request(method, &url).bearer_auth(&self.token);
        if let Some(body) = body {
            request = request
                .header("Content-Type", "application/json")
                .body(body);
        }
        let request = request.build().map_err(|err| {
            let reason = sanitize(err);
            warn!(error = %reason, "failed to build gateway request");
            format!("{call}: build request: {reason}")
        })?;

        let mut response = tokio::select! {
            biased;
            () = ctx.cancelled() => return Err(format!("{call}: cancelled before the gateway answered (the tool call timed out or was stopped)")),
            res = self.client.execute(request) => res.map_err(|err| {
                let reason = transport(err);
                warn!(error = %reason, "gateway transport error");
                format!("{call}: {reason}")
            })?,
        };
        let status = response.status().as_u16();

        let mut bytes: Vec<u8> = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => bytes.extend_from_slice(&chunk),
                Ok(None) => break,
                Err(err) => {
                    let reason = sanitize(err);
                    warn!(error = %reason, status, read = bytes.len(), "failed to read gateway response body");
                    return Err(format!(
                        "{call}: reading the response body (HTTP {status}) failed after {} bytes: {reason}",
                        bytes.len()
                    ));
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
    cause_chain(&err.without_url())
}

fn transport(err: reqwest::Error) -> String {
    let kind = if err.is_timeout() {
        "the gateway did not answer in time"
    } else if err.is_connect() {
        "could not connect to the gateway"
    } else {
        "the request to the gateway failed"
    };
    format!("{kind}: {}", sanitize(err))
}

pub(crate) fn gateway_error(response: &ApiResponse) -> String {
    let detail = serde_json::from_str::<serde_json::Value>(&response.body)
        .ok()
        .and_then(|value| value.get("error")?.as_str().map(str::to_owned))
        .unwrap_or_else(|| response.body.trim().to_owned());
    if detail.is_empty() {
        format!("gateway answered HTTP {}", response.status)
    } else {
        format!("gateway answered HTTP {}: {detail}", response.status)
    }
}

pub(crate) fn passthrough(response: ApiResponse) -> ToolResult {
    if response.status >= 400 {
        ToolResult::error(gateway_error(&response))
    } else {
        ToolResult::ok(response.body)
    }
}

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

const MISSING_ID: &str = "missing required field: id";

fn require_id(input: &[u8]) -> Result<String, String> {
    match parse_input::<IdArgs>(input) {
        Ok(args) if !args.id.is_empty() => Ok(args.id),
        Ok(_) => Err(MISSING_ID.to_owned()),
        Err(err) => Err(err.to_string()),
    }
}

#[derive(Debug, Default, Clone)]
pub struct ListAgentsTool {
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

#[derive(Debug, Default, Clone)]
pub struct GetAgentTool {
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
        let id = match require_id(input) {
            Ok(id) => id,
            Err(reason) => return Ok(ToolResult::error(reason)),
        };
        let path = format!("/api/v1/agents/{id}");
        let response = simple_call!(self.config, ctx, Method::GET, &path, None);
        Ok(passthrough(response))
    }
}

#[derive(Debug, Default, Clone)]
pub struct CreateAgentTool {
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

#[derive(Debug, Default, Clone)]
pub struct UpdateAgentTool {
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
        let Some(id_raw) = args.remove("id") else {
            return Ok(ToolResult::error(MISSING_ID));
        };
        let id = match serde_json::from_str::<String>(id_raw.get()) {
            Ok(id) if !id.is_empty() => id,
            Ok(_) => return Ok(ToolResult::error(MISSING_ID)),
            Err(err) => return Ok(ToolResult::error(format!("invalid input: id: {err}"))),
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

#[derive(Debug, Default, Clone)]
pub struct DeleteAgentTool {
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
        let id = match require_id(input) {
            Ok(id) => id,
            Err(reason) => return Ok(ToolResult::error(reason)),
        };
        let path = format!("/api/v1/agents/{id}");
        let response = simple_call!(self.config, ctx, Method::DELETE, &path, None);
        if response.status >= 400 {
            return Ok(ToolResult::error(gateway_error(&response)));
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

    #[rstest::rstest]
    #[case(
        401,
        r#"{"error":"invalid token"}"#,
        "gateway answered HTTP 401: invalid token"
    )]
    #[case(
        500,
        "upstream exploded\n",
        "gateway answered HTTP 500: upstream exploded"
    )]
    #[case(
        404,
        r#"{"detail":"x"}"#,
        r#"gateway answered HTTP 404: {"detail":"x"}"#
    )]
    #[case(502, "", "gateway answered HTTP 502")]
    fn gateway_error_names_status_and_error_text(
        #[case] status: u16,
        #[case] body: &str,
        #[case] expected: &str,
    ) {
        let response = ApiResponse {
            status,
            body: body.to_owned(),
        };
        assert_eq!(gateway_error(&response), expected);
    }

    #[tokio::test]
    async fn transport_error_names_the_cause_and_hides_url() {
        let tool = ListAgentsTool {
            config: Some(ApiConfig {
                url: "http://127.0.0.1:1".to_string(),
                token: "secret".to_string(),
            }),
        };
        let res = exec(&tool, "{}").await;
        assert!(res.is_error);
        assert!(
            res.content
                .starts_with("api call GET /api/v1/agents: could not connect to the gateway: "),
            "{}",
            res.content
        );
        assert!(
            res.content.contains("Connection refused"),
            "{}",
            res.content
        );
        assert!(!res.content.contains("127.0.0.1"), "{}", res.content);
        assert!(!res.content.contains("secret"), "{}", res.content);
    }

    #[tokio::test]
    async fn a_cancelled_call_says_it_was_cancelled() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(30)))
            .mount(&server)
            .await;
        let tool = ListAgentsTool {
            config: cfg(&server),
        };
        let ctx = CancellationToken::new();
        ctx.cancel();
        let res = tool.execute(&ctx, b"{}").await.expect("execute");
        assert!(res.is_error);
        assert_eq!(
            res.content,
            "api call GET /api/v1/agents: cancelled before the gateway answered (the tool call timed out or was stopped)"
        );
    }

    async fn cut_short_server() -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 4096];
            let _read = stream.read(&mut request).await.unwrap();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\npartial")
                .await
                .unwrap();
        });
        format!("http://{address}")
    }

    #[tokio::test]
    async fn a_body_cut_short_is_an_error_not_a_truncated_answer() {
        let url = cut_short_server().await;
        let tool = ListAgentsTool {
            config: Some(ApiConfig {
                url: url.clone(),
                token: "secret".to_string(),
            }),
        };
        let res = exec(&tool, "{}").await;
        assert!(res.is_error, "{}", res.content);
        assert!(
            res.content.starts_with(
                "api call GET /api/v1/agents: reading the response body (HTTP 200) failed after "
            ),
            "{}",
            res.content
        );
        assert!(!res.content.contains(&url), "{}", res.content);
        assert!(!res.content.contains("secret"), "{}", res.content);
    }

    #[tokio::test]
    async fn get_agent_happy_path() {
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
    }

    #[rstest::rstest]
    #[case::empty_object("{}", "missing required field: id")]
    #[case::null("null", "missing required field: id")]
    #[case::empty_id(r#"{"id":""}"#, "missing required field: id")]
    #[case::id_not_a_string(
        r#"{"id":5}"#,
        "invalid input: invalid type: integer `5`, expected a string"
    )]
    #[case::not_json("not json", "invalid input: expected ident")]
    #[tokio::test]
    async fn a_bad_id_says_what_is_wrong_with_it(#[case] input: &str, #[case] expected: &str) {
        for res in [
            exec(&GetAgentTool::default(), input).await,
            exec(&DeleteAgentTool::default(), input).await,
        ] {
            assert!(res.is_error, "{input}");
            assert!(
                res.content.starts_with(expected),
                "{input}: {}",
                res.content
            );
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

    #[rstest::rstest]
    #[case::missing(r#"{"name":"X"}"#, "missing required field: id")]
    #[case::empty(r#"{"id":""}"#, "missing required field: id")]
    #[case::not_a_string(
        r#"{"id":5}"#,
        "invalid input: id: invalid type: integer `5`, expected a string"
    )]
    #[tokio::test]
    async fn update_agent_says_what_is_wrong_with_the_id(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        let res = exec(&UpdateAgentTool::default(), input).await;
        assert!(res.is_error, "{input}");
        assert!(
            res.content.starts_with(expected),
            "{input}: {}",
            res.content
        );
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
