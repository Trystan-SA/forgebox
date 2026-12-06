use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::watch;

use super::Progress;
use crate::{Error, ExecResult};

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub(crate) struct AgentRequest {
    pub tool_name: String,
    pub input: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct AgentResponse {
    pub output: String,
    pub is_error: bool,
    pub duration_ms: i64,
}

pub(crate) fn timeout_seconds(timeout: Option<Duration>) -> Option<u64> {
    timeout.map(|limit| limit.as_secs() + u64::from(limit.subsec_nanos() > 0))
}

async fn connect(uds_path: &Path, port: u32) -> Result<BufReader<UnixStream>, Error> {
    let stream = UnixStream::connect(uds_path)
        .await
        .map_err(|err| Error::Agent(format!("dial vsock uds {}: {err}", uds_path.display())))?;
    let mut reader = BufReader::new(stream);
    reader
        .get_mut()
        .write_all(format!("CONNECT {port}\n").as_bytes())
        .await
        .map_err(|err| Error::Agent(format!("send vsock CONNECT: {err}")))?;
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .await
        .map_err(|err| Error::Agent(format!("read vsock CONNECT reply: {err}")))?;
    let line = line.trim_end_matches(['\r', '\n']);
    if !line.starts_with("OK ") {
        return Err(Error::Agent(format!("vsock CONNECT refused: {line:?}")));
    }
    Ok(reader)
}

pub(crate) async fn probe(uds_path: &Path, port: u32) -> Result<(), Error> {
    connect(uds_path, port).await.map(drop)
}

pub(crate) async fn wait_for_agent(
    uds_path: &Path,
    port: u32,
    interval: Duration,
    progress: &watch::Sender<Progress>,
) {
    while let Err(err) = probe(uds_path, port).await {
        Progress::failed_attempt(progress, err);
        tokio::time::sleep(interval).await;
    }
}

pub(crate) async fn call(
    uds_path: &Path,
    port: u32,
    tool: &str,
    input: &Value,
    timeout: Option<Duration>,
) -> Result<ExecResult, Error> {
    let round_trip = round_trip(uds_path, port, tool, input, timeout);
    match timeout {
        Some(limit) => tokio::time::timeout(limit, round_trip)
            .await
            .map_err(|_| Error::Timeout(limit))?,
        None => round_trip.await,
    }
}

async fn round_trip(
    uds_path: &Path,
    port: u32,
    tool: &str,
    input: &Value,
    timeout: Option<Duration>,
) -> Result<ExecResult, Error> {
    let mut reader = connect(uds_path, port).await?;
    let mut request = serde_json::to_vec(&AgentRequest {
        tool_name: tool.to_owned(),
        input: input.clone(),
        timeout_seconds: timeout_seconds(timeout),
    })
    .map_err(|err| Error::Agent(format!("encode request: {err}")))?;
    request.push(b'\n');
    reader
        .get_mut()
        .write_all(&request)
        .await
        .map_err(|err| Error::Agent(format!("send request for tool {tool}: {err}")))?;
    let response = read_response(&mut reader).await?;
    Ok(ExecResult {
        content: response.output,
        is_error: response.is_error,
        duration_ms: u64::try_from(response.duration_ms).unwrap_or(0),
    })
}

async fn read_response(reader: &mut BufReader<UnixStream>) -> Result<AgentResponse, Error> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        let read = reader
            .read(&mut chunk)
            .await
            .map_err(|err| Error::Agent(format!("decode response: {err}")))?;
        if read == 0 {
            return Err(Error::Agent(
                "decode response: connection closed before a response".to_owned(),
            ));
        }
        buffer.extend_from_slice(&chunk[..read]);
        match serde_json::Deserializer::from_slice(&buffer)
            .into_iter::<AgentResponse>()
            .next()
        {
            Some(Ok(response)) => return Ok(response),
            Some(Err(err)) if err.is_eof() => {}
            Some(Err(err)) => return Err(Error::Agent(format!("decode response: {err}"))),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rstest::rstest;
    use serde_json::json;
    use tokio::net::UnixListener;

    use super::*;

    fn socket() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::Builder::new().prefix("ebx-").tempdir().unwrap();
        let path = dir.path().join("vsock.sock");
        (dir, path)
    }

    async fn read_line(reader: &mut BufReader<UnixStream>) -> String {
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        line
    }

    #[rstest]
    #[case(None, None)]
    #[case(Some(Duration::from_secs(30)), Some(30))]
    #[case(Some(Duration::from_millis(500)), Some(1))]
    #[case(Some(Duration::from_millis(1500)), Some(2))]
    #[case(Some(Duration::ZERO), Some(0))]
    fn the_timeout_is_rounded_up_to_whole_seconds(
        #[case] timeout: Option<Duration>,
        #[case] expected: Option<u64>,
    ) {
        assert_eq!(timeout_seconds(timeout), expected);
    }

    #[test]
    fn a_request_leaves_out_an_absent_timeout() {
        let request = AgentRequest {
            tool_name: "bash".into(),
            input: json!({"command": "ls"}),
            timeout_seconds: None,
        };
        assert_eq!(
            serde_json::to_value(&request).unwrap(),
            json!({"tool_name": "bash", "input": {"command": "ls"}})
        );
    }

    #[test]
    fn a_response_written_by_the_guest_agent_is_decoded() {
        let written = serde_json::to_vec(&fb_agent::agent::Response {
            output: "hi\n".into(),
            is_error: true,
            duration_ms: 12,
        })
        .unwrap();
        let read: AgentResponse = serde_json::from_slice(&written).unwrap();
        assert_eq!(
            read,
            AgentResponse {
                output: "hi\n".into(),
                is_error: true,
                duration_ms: 12
            }
        );
    }

    #[tokio::test]
    async fn a_call_connects_sends_one_request_and_reads_one_response_without_the_close() {
        let (_dir, path) = socket();
        let listener = UnixListener::bind(&path).unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            let connect = read_line(&mut reader).await;
            reader.get_mut().write_all(b"OK 1\n").await.unwrap();
            let request = read_line(&mut reader).await;
            let response = serde_json::to_vec(&fb_agent::agent::Response {
                output: "done".into(),
                is_error: false,
                duration_ms: 5,
            })
            .unwrap();
            reader.get_mut().write_all(&response).await.unwrap();
            tokio::time::sleep(Duration::from_secs(30)).await;
            (connect, request)
        });
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            call(
                &path,
                10000,
                "bash",
                &json!({"command": "ls"}),
                Some(Duration::from_millis(1200)),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(result.content, "done");
        assert!(!result.is_error);
        assert_eq!(result.duration_ms, 5);
        server.abort();
    }

    #[tokio::test]
    async fn the_request_on_the_wire_is_a_json_line_with_the_rounded_timeout() {
        let (_dir, path) = socket();
        let listener = UnixListener::bind(&path).unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            let connect = read_line(&mut reader).await;
            reader.get_mut().write_all(b"OK 1\n").await.unwrap();
            let request = read_line(&mut reader).await;
            reader
                .get_mut()
                .write_all(br#"{"output":"","is_error":false,"duration_ms":0}"#)
                .await
                .unwrap();
            (connect, request)
        });
        call(
            &path,
            10000,
            "bash",
            &json!({"command": "ls"}),
            Some(Duration::from_millis(1200)),
        )
        .await
        .unwrap();
        let (connect, request) = server.await.unwrap();
        assert_eq!(connect, "CONNECT 10000\n");
        let request: Value = serde_json::from_str(&request).unwrap();
        assert_eq!(
            request,
            json!({"tool_name": "bash", "input": {"command": "ls"}, "timeout_seconds": 2})
        );
    }

    #[rstest]
    #[case("REJECTED 10000\n")]
    #[case("nope\n")]
    #[case("")]
    #[tokio::test]
    async fn a_connect_that_is_not_ok_is_a_refusal(#[case] reply: &'static str) {
        let (_dir, path) = socket();
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            read_line(&mut reader).await;
            reader.get_mut().write_all(reply.as_bytes()).await.unwrap();
        });
        let err = probe(&path, 10000).await.unwrap_err();
        assert!(matches!(err, Error::Agent(_)), "{err:?}");
    }

    #[tokio::test]
    async fn the_bytes_that_arrive_behind_the_ok_line_are_not_lost() {
        let (_dir, path) = socket();
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            read_line(&mut reader).await;
            reader
                .get_mut()
                .write_all(b"OK 1\n{\"output\":\"early\",\"is_error\":false,\"duration_ms\":0}")
                .await
                .unwrap();
            read_line(&mut reader).await;
        });
        let result = call(&path, 10000, "x", &Value::Null, None).await.unwrap();
        assert_eq!(result.content, "early");
    }

    #[tokio::test]
    async fn a_connection_closed_before_a_response_is_an_error() {
        let (_dir, path) = socket();
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            read_line(&mut reader).await;
            reader
                .get_mut()
                .write_all(b"OK 1\n{\"output\":")
                .await
                .unwrap();
        });
        let err = call(&path, 10000, "x", &Value::Null, None)
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Agent(_)), "{err:?}");
    }

    #[tokio::test]
    async fn a_call_that_outlasts_its_timeout_is_a_timeout() {
        let (_dir, path) = socket();
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            read_line(&mut reader).await;
            reader.get_mut().write_all(b"OK 1\n").await.unwrap();
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        let err = call(
            &path,
            10000,
            "x",
            &Value::Null,
            Some(Duration::from_millis(100)),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, Error::Timeout(_)), "{err:?}");
    }

    #[tokio::test]
    async fn waiting_for_the_agent_returns_once_it_accepts() {
        let (_dir, path) = socket();
        let bind = path.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let listener = UnixListener::bind(&bind).unwrap();
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            read_line(&mut reader).await;
            reader.get_mut().write_all(b"OK 1\n").await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
        });
        let (progress, _seen) = watch::channel(Progress::waiting("the agent"));
        tokio::time::timeout(
            Duration::from_secs(5),
            wait_for_agent(&path, 10000, Duration::from_millis(20), &progress),
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn waiting_for_the_agent_keeps_the_error_of_the_last_attempt() {
        let (_dir, path) = socket();
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(stream);
                read_line(&mut reader).await;
                reader
                    .get_mut()
                    .write_all(b"REJECTED 10000\n")
                    .await
                    .unwrap();
            }
        });
        let (progress, seen) = watch::channel(Progress::waiting("the agent"));
        let waited = tokio::time::timeout(
            Duration::from_millis(200),
            wait_for_agent(&path, 10000, Duration::from_millis(20), &progress),
        )
        .await;
        assert!(waited.is_err());
        let last = seen.borrow().last_error.clone().unwrap();
        assert_eq!(last, "agent: vsock CONNECT refused: \"REJECTED 10000\"");
    }
}
