//! The in-VM agent loop: receives one tool request per connection and returns the result.
//!
//! # Wire protocol (host to agent, over vsock port 10000)
//!
//! There is no length prefix: both directions are single JSON documents, and each
//! connection carries exactly one request and one response.
//!
//! 1. The host connects and writes one JSON object (the [`Request`]):
//!    `{"tool_name": string, "input": <any JSON>, "timeout_seconds": int}`.
//!    `input` is passed to the tool verbatim; `timeout_seconds` is optional (omitted
//!    when zero) and a value `<= 0` means the default of 60 seconds. The agent stops
//!    reading at the end of the JSON object (bytes after it are ignored) and does not
//!    wait for EOF, so the host may or may not half-close after writing.
//! 2. The agent runs the tool; the request deadline cancels the tool when it expires.
//! 3. The agent writes one JSON object followed by `\n` (the [`Response`]):
//!    `{"output": string, "is_error": bool, "duration_ms": int}` and closes the connection.
//! 4. An unknown tool yields `output = "unknown tool: <name>"`, a tool hard failure
//!    yields `output = "tool error: <reason>"`, both with `is_error = true`; otherwise
//!    `output` / `is_error` come from the tool result.
//! 5. A request that cannot be decoded gets no response: the agent logs it and closes
//!    the connection.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tracing::{error, info};

use crate::tools::{CancellationToken, Registry};

/// Request timeout applied when the host does not give one.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

/// Agent configuration.
#[derive(Clone)]
pub struct Config {
    /// Tools the agent can run.
    pub tools: Arc<Registry>,
    /// Working directory of the VM workspace.
    pub workdir: String,
}

/// Executes tools inside a sandboxed VM environment.
pub struct Agent {
    tools: Arc<Registry>,
    workdir: String,
}

/// A tool execution request received from the host.
#[derive(Debug, Deserialize)]
pub struct Request {
    /// Name of the tool to run.
    #[serde(default)]
    pub tool_name: String,
    /// Raw JSON tool input; `None` when the field is absent.
    #[serde(default, deserialize_with = "deserialize_input")]
    pub input: Option<Box<RawValue>>,
    /// Timeout in seconds; zero or negative selects the default.
    #[serde(default)]
    pub timeout_seconds: i64,
}

fn deserialize_input<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Box<RawValue>>, D::Error> {
    Box::<RawValue>::deserialize(d).map(Some)
}

/// The result sent back to the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Response {
    /// Tool output text.
    pub output: String,
    /// Whether `output` describes a failure.
    pub is_error: bool,
    /// Wall-clock execution time.
    pub duration_ms: i64,
}

/// Failure to read a request from a connection.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// The connection failed while reading.
    #[error("read request: {0}")]
    Io(#[source] std::io::Error),
    /// The bytes are not a valid request document.
    #[error("decode request: {0}")]
    Decode(#[source] serde_json::Error),
    /// The connection closed in the middle of the document.
    #[error("decode request: unexpected EOF")]
    UnexpectedEof,
}

impl Agent {
    /// Creates a new in-VM agent.
    pub fn new(config: Config) -> Self {
        Self {
            tools: config.tools,
            workdir: config.workdir,
        }
    }

    /// Working directory the agent was configured with.
    pub fn workdir(&self) -> &str {
        &self.workdir
    }

    /// Processes a single connection: one request, one response.
    ///
    /// `ctx` is the agent-wide shutdown token; it cancels the running tool.
    pub async fn handle_connection<S>(&self, ctx: &CancellationToken, mut conn: S)
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let request = match read_request(&mut conn).await {
            Ok(Some(request)) => request,
            Ok(None) => return,
            Err(err) => {
                error!(error = %err, "failed to decode request");
                return;
            }
        };

        info!(tool = %request.tool_name, "executing tool");
        let start = Instant::now();
        let timeout = u64::try_from(request.timeout_seconds)
            .ok()
            .filter(|secs| *secs > 0)
            .map_or(DEFAULT_TIMEOUT, Duration::from_secs);

        let exec_ctx = ctx.child_token();
        let timer = {
            let exec_ctx = exec_ctx.clone();
            tokio::spawn(async move {
                tokio::time::sleep(timeout).await;
                exec_ctx.cancel();
            })
        };
        let mut response = self.execute_tool(&exec_ctx, &request).await;
        timer.abort();
        response.duration_ms = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);

        if let Err(err) = write_response(&mut conn, &response).await {
            error!(error = %err, "failed to encode response");
        }
    }

    async fn execute_tool(&self, ctx: &CancellationToken, request: &Request) -> Response {
        let Some(tool) = self.tools.get(&request.tool_name) else {
            return Response {
                output: format!("unknown tool: {}", request.tool_name),
                is_error: true,
                duration_ms: 0,
            };
        };
        let input = request.input.as_ref().map_or("", |raw| raw.get());
        match tool.execute(ctx, input.as_bytes()).await {
            Ok(result) => Response {
                output: result.content,
                is_error: result.is_error,
                duration_ms: 0,
            },
            Err(err) => Response {
                output: format!("tool error: {err}"),
                is_error: true,
                duration_ms: 0,
            },
        }
    }
}

/// Reads one JSON request object, stopping at its closing brace.
///
/// Returns `Ok(None)` when the peer closed the connection without sending anything.
pub async fn read_request<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<Option<Request>, ReadError> {
    let mut buf: Vec<u8> = Vec::new();
    let mut scan = Scanner::default();
    loop {
        let n = reader.read_buf(&mut buf).await.map_err(ReadError::Io)?;
        if n == 0 {
            if buf.iter().all(u8::is_ascii_whitespace) {
                return Ok(None);
            }
            return match serde_json::from_slice::<Request>(&buf) {
                Err(err) if !err.is_eof() => Err(ReadError::Decode(err)),
                _ => Err(ReadError::UnexpectedEof),
            };
        }
        if let Some(end) = scan.feed(&buf) {
            return serde_json::from_slice(&buf[..end])
                .map(Some)
                .map_err(ReadError::Decode);
        }
    }
}

/// Incrementally finds the end of the first top-level JSON object in a growing buffer.
#[derive(Default)]
struct Scanner {
    pos: usize,
    started: bool,
    depth: usize,
    in_string: bool,
    escaped: bool,
}

impl Scanner {
    /// Scans bytes not yet seen; returns the document length once the object is closed.
    /// Anything that does not start with `{` is returned whole so that serde reports it.
    fn feed(&mut self, buf: &[u8]) -> Option<usize> {
        while self.pos < buf.len() {
            let b = buf[self.pos];
            self.pos += 1;
            if !self.started {
                if b.is_ascii_whitespace() {
                    continue;
                }
                if b != b'{' {
                    return Some(buf.len());
                }
                self.started = true;
                self.depth = 1;
                continue;
            }
            if self.in_string {
                match (self.escaped, b) {
                    (true, _) => self.escaped = false,
                    (false, b'\\') => self.escaped = true,
                    (false, b'"') => self.in_string = false,
                    _ => {}
                }
                continue;
            }
            match b {
                b'"' => self.in_string = true,
                b'{' | b'[' => self.depth += 1,
                b'}' | b']' => {
                    self.depth -= 1;
                    if self.depth == 0 {
                        return Some(self.pos);
                    }
                }
                _ => {}
            }
        }
        None
    }
}

async fn write_response<W: AsyncWrite + Unpin>(
    writer: &mut W,
    response: &Response,
) -> std::io::Result<()> {
    let mut bytes = serde_json::to_vec(response).map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    writer.write_all(&bytes).await?;
    writer.shutdown().await
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use tokio::io::duplex;

    use super::*;
    use crate::tools::{Tool, ToolError, ToolResult};

    struct Echo;

    #[async_trait]
    impl Tool for Echo {
        fn name(&self) -> &str {
            "echo"
        }

        async fn execute(
            &self,
            _ctx: &CancellationToken,
            input: &[u8],
        ) -> Result<ToolResult, ToolError> {
            Ok(ToolResult::ok(String::from_utf8_lossy(input)))
        }
    }

    struct Failing;

    #[async_trait]
    impl Tool for Failing {
        fn name(&self) -> &str {
            "failing"
        }

        async fn execute(
            &self,
            _ctx: &CancellationToken,
            input: &[u8],
        ) -> Result<ToolResult, ToolError> {
            crate::tools::parse_input::<serde_json::Value>(input)?;
            Ok(ToolResult::error("bad"))
        }
    }

    struct Sleeper;

    #[async_trait]
    impl Tool for Sleeper {
        fn name(&self) -> &str {
            "sleeper"
        }

        async fn execute(
            &self,
            ctx: &CancellationToken,
            _input: &[u8],
        ) -> Result<ToolResult, ToolError> {
            ctx.cancelled().await;
            Ok(ToolResult::error("cancelled"))
        }
    }

    fn agent() -> Agent {
        let mut registry = Registry::new();
        registry.register(Arc::new(Echo));
        registry.register(Arc::new(Failing));
        registry.register(Arc::new(Sleeper));
        Agent::new(Config {
            tools: Arc::new(registry),
            workdir: "/workspace".to_string(),
        })
    }

    async fn roundtrip(request: &[u8]) -> Option<String> {
        let (mut host, guest) = duplex(1 << 16);
        let agent = agent();
        let ctx = CancellationToken::new();
        let task = tokio::spawn(async move { agent.handle_connection(&ctx, guest).await });
        host.write_all(request).await.expect("write");
        host.shutdown().await.expect("shutdown");
        let mut out = String::new();
        host.read_to_string(&mut out).await.expect("read");
        task.await.expect("join");
        (!out.is_empty()).then_some(out)
    }

    #[tokio::test]
    async fn protocol_cases() {
        let cases: [(&str, &str, &str, bool); 4] = [
            (
                "echo",
                r#"{"tool_name":"echo","input":{"a": [1, "}"]}}"#,
                r#"{"a": [1, "}"]}"#,
                false,
            ),
            (
                "unknown",
                r#"{"tool_name":"nope","input":{}}"#,
                "unknown tool: nope",
                true,
            ),
            (
                "hard error",
                r#"{"tool_name":"failing","input":}"#,
                "",
                true,
            ),
            (
                "tool error",
                r#"{"tool_name":"failing"}"#,
                "tool error: invalid input: EOF while parsing a value at line 1 column 0",
                true,
            ),
        ];
        for (name, request, want_output, want_error) in cases {
            let Some(raw) = roundtrip(request.as_bytes()).await else {
                assert_eq!(name, "hard error", "{name}: no response");
                continue;
            };
            assert!(raw.ends_with('\n'), "{name}");
            let resp: Response = serde_json::from_str(&raw).expect("response json");
            assert_eq!(resp.output, want_output, "{name}");
            assert_eq!(resp.is_error, want_error, "{name}");
        }
    }

    #[tokio::test]
    async fn response_field_names() {
        let raw = roundtrip(br#"{"tool_name":"echo","input":null}"#)
            .await
            .expect("response");
        let value: serde_json::Value = serde_json::from_str(&raw).expect("json");
        assert_eq!(value["output"], "null");
        assert_eq!(value["is_error"], false);
        assert!(value["duration_ms"].is_number());
    }

    #[tokio::test]
    async fn empty_connection_gets_no_response() {
        assert!(roundtrip(b"").await.is_none());
        assert!(roundtrip(b"  \n").await.is_none());
    }

    #[tokio::test]
    async fn truncated_request_gets_no_response() {
        assert!(roundtrip(br#"{"tool_name":"echo""#).await.is_none());
    }

    #[tokio::test]
    async fn request_timeout_cancels_tool() {
        let started = Instant::now();
        let raw = roundtrip(br#"{"tool_name":"sleeper","input":{},"timeout_seconds":1}"#)
            .await
            .expect("response");
        let resp: Response = serde_json::from_str(&raw).expect("json");
        assert_eq!(resp.output, "cancelled");
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(resp.duration_ms >= 900);
    }

    #[tokio::test]
    async fn shutdown_token_cancels_tool() {
        let (mut host, guest) = duplex(1 << 16);
        let agent = agent();
        let ctx = CancellationToken::new();
        let child = ctx.clone();
        let task = tokio::spawn(async move { agent.handle_connection(&child, guest).await });
        host.write_all(br#"{"tool_name":"sleeper","input":{}}"#)
            .await
            .expect("write");
        tokio::time::sleep(Duration::from_millis(100)).await;
        ctx.cancel();
        let mut out = String::new();
        host.read_to_string(&mut out).await.expect("read");
        task.await.expect("join");
        assert!(out.contains("cancelled"));
    }

    #[tokio::test]
    async fn large_request_is_read_incrementally() {
        let big = "x".repeat(300_000);
        let request = format!(r#"{{"tool_name":"echo","input":{{"c":"{big}"}}}}"#);
        let (mut host, guest) = duplex(4096);
        let agent = agent();
        let ctx = CancellationToken::new();
        let task = tokio::spawn(async move { agent.handle_connection(&ctx, guest).await });
        let writer = tokio::spawn(async move {
            host.write_all(request.as_bytes()).await.expect("write");
            let mut out = String::new();
            host.read_to_string(&mut out).await.expect("read");
            out
        });
        let out = writer.await.expect("join");
        task.await.expect("join");
        let resp: Response = serde_json::from_str(&out).expect("json");
        assert!(resp.output.len() > 300_000);
    }
}
