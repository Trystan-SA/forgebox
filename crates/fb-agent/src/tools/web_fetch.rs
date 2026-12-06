use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::Method;
use serde::Deserialize;

use super::http::cause_chain;
use super::{CancellationToken, Tool, ToolError, ToolResult, parse_input};

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_BODY: usize = 1 << 20;

#[derive(Debug, Default, Clone, Copy)]
pub struct WebFetchTool;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Input {
    url: String,
    method: String,
    headers: BTreeMap<String, String>,
}

#[async_trait]
impl Tool for WebFetchTool {
    fn name(&self) -> &str {
        "web_fetch"
    }

    async fn execute(
        &self,
        ctx: &CancellationToken,
        input: &[u8],
    ) -> Result<ToolResult, ToolError> {
        let input: Input = parse_input(input)?;
        if input.url.is_empty() {
            return Ok(ToolResult::error("url is required"));
        }
        let method = if input.method.is_empty() {
            "GET"
        } else {
            &input.method
        };
        let method = match Method::from_bytes(method.as_bytes()) {
            Ok(method) => method,
            Err(_) => {
                return Ok(ToolResult::error(format!(
                    "invalid request: net/http: invalid method {method:?}"
                )));
            }
        };

        let client = match super::http::client(Some(TIMEOUT)) {
            Ok(client) => client,
            Err(err) => return Ok(ToolResult::error(format!("fetch error: {err}"))),
        };
        let mut request = client.request(method, &input.url);
        for (name, value) in &input.headers {
            request = request.header(name, value);
        }
        let request = match request.build() {
            Ok(request) => request,
            Err(err) => {
                return Ok(ToolResult::error(format!(
                    "invalid request: {}",
                    cause_chain(&err)
                )));
            }
        };

        let mut response = tokio::select! {
            res = client.execute(request) => match res {
                Ok(response) => response,
                Err(err) => return Ok(ToolResult::error(format!("fetch error: {}", cause_chain(&err)))),
            },
            () = ctx.cancelled() => {
                return Ok(ToolResult::error("fetch error: context canceled"));
            }
        };
        let status = response.status().as_u16();

        let mut body: Vec<u8> = Vec::new();
        while body.len() < MAX_BODY {
            let chunk = tokio::select! {
                chunk = response.chunk() => chunk,
                () = ctx.cancelled() => {
                    return Ok(ToolResult::error("read error: context canceled"));
                }
            };
            match chunk {
                Ok(Some(chunk)) => {
                    let room = MAX_BODY - body.len();
                    body.extend_from_slice(&chunk[..chunk.len().min(room)]);
                }
                Ok(None) => break,
                Err(err) => {
                    return Ok(ToolResult::error(format!(
                        "read error after {} bytes (HTTP {status}): {}",
                        body.len(),
                        cause_chain(&err)
                    )));
                }
            }
        }

        Ok(ToolResult::ok(format!(
            "HTTP {status}\n\n{}",
            String::from_utf8_lossy(&body)
        )))
    }
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    async fn run(input: serde_json::Value) -> ToolResult {
        WebFetchTool
            .execute(&CancellationToken::new(), input.to_string().as_bytes())
            .await
            .expect("execute")
    }

    #[test]
    fn name() {
        assert_eq!(WebFetchTool.name(), "web_fetch");
    }

    #[tokio::test]
    async fn missing_url_is_error() {
        let res = run(serde_json::json!({})).await;
        assert!(res.is_error);
        assert_eq!(res.content, "url is required");
    }

    #[tokio::test]
    async fn invalid_json_is_hard_error() {
        let res = WebFetchTool
            .execute(&CancellationToken::new(), b"{bad")
            .await;
        assert!(res.is_err());
    }

    #[tokio::test]
    async fn fetches_status_and_body() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/hello"))
            .and(header("x-test", "1"))
            .respond_with(ResponseTemplate::new(404).set_body_string("nope"))
            .mount(&server)
            .await;
        let res = run(serde_json::json!({
            "url": format!("{}/hello", server.uri()),
            "headers": {"x-test": "1"}
        }))
        .await;
        assert!(!res.is_error);
        assert_eq!(res.content, "HTTP 404\n\nnope");
    }

    #[tokio::test]
    async fn custom_method_and_body_limit() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string("x".repeat(MAX_BODY + 500)))
            .mount(&server)
            .await;
        let res = run(serde_json::json!({"url": server.uri(), "method": "POST"})).await;
        assert!(!res.is_error);
        assert_eq!(res.content.len(), "HTTP 200\n\n".len() + MAX_BODY);
    }

    #[tokio::test]
    async fn invalid_method_and_unreachable_host() {
        let res =
            run(serde_json::json!({"url": "http://127.0.0.1:1/", "method": "BAD METHOD"})).await;
        assert!(res.is_error);
        assert!(res.content.starts_with("invalid request: "));
        let res = run(serde_json::json!({"url": "http://127.0.0.1:1/"})).await;
        assert!(res.is_error);
        assert!(res.content.starts_with("fetch error: "));
    }

    #[rstest::rstest]
    #[case::refused("http://127.0.0.1:1/", &["fetch error: ", "http://127.0.0.1:1/", "Connection refused"])]
    #[case::bad_url("http://[::1/", &["invalid request: ", "invalid IPv6 address"])]
    #[tokio::test]
    async fn a_failed_fetch_names_its_cause(#[case] url: &str, #[case] expected: &[&str]) {
        let res = run(serde_json::json!({ "url": url })).await;
        assert!(res.is_error);
        for fragment in expected {
            assert!(
                res.content.contains(fragment),
                "{fragment:?} in {:?}",
                res.content
            );
        }
    }

    #[tokio::test]
    async fn a_body_cut_short_names_how_much_arrived() {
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
        let res = run(serde_json::json!({ "url": format!("http://{address}/") })).await;
        assert!(res.is_error, "{}", res.content);
        assert!(
            res.content.starts_with("read error after "),
            "{}",
            res.content
        );
        assert!(res.content.contains("(HTTP 200): "), "{}", res.content);
    }
}

#[cfg(test)]
mod network_tests {
    use super::*;

    #[tokio::test]
    #[ignore = "needs outbound internet access"]
    async fn https_fetch_with_pure_rust_tls() {
        let res = WebFetchTool
            .execute(
                &CancellationToken::new(),
                br#"{"url":"https://example.com"}"#,
            )
            .await
            .expect("execute");
        assert!(!res.is_error, "{}", res.content);
        assert!(res.content.starts_with("HTTP 200"));
    }
}
