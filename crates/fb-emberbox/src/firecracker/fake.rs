use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fb_agent::tools::CancellationToken;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::process::{Child, Command};

use super::Launcher;
use super::api::Vsock;
use crate::Error;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AgentMode {
    Answers,
    Refuses,
    Absent,
}

type Put = (String, Vec<u8>);

pub(crate) struct FakeVmm {
    puts: Arc<Mutex<Vec<Put>>>,
    stopped: CancellationToken,
    fail_on: Option<&'static str>,
    agent: AgentMode,
}

impl FakeVmm {
    pub(crate) fn new() -> Arc<Self> {
        Self::with(None, AgentMode::Answers)
    }

    pub(crate) fn with(fail_on: Option<&'static str>, agent: AgentMode) -> Arc<Self> {
        Arc::new(Self {
            puts: Arc::default(),
            stopped: CancellationToken::new(),
            fail_on,
            agent,
        })
    }

    pub(crate) fn puts(&self) -> Vec<Put> {
        self.puts.lock().unwrap().clone()
    }

    pub(crate) fn stop(&self) {
        self.stopped.cancel();
    }
}

impl Drop for FakeVmm {
    fn drop(&mut self) {
        self.stopped.cancel();
    }
}

#[async_trait]
impl Launcher for Arc<FakeVmm> {
    async fn launch(&self, api_path: &Path, _log: std::fs::File) -> Result<Child, Error> {
        let listener =
            UnixListener::bind(api_path).map_err(|err| Error::Boot(format!("fake api: {err}")))?;
        let fake = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = fake.stopped.cancelled() => return,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { return };
                        tokio::spawn(serve_api(Arc::clone(&fake), stream));
                    }
                }
            }
        });
        Command::new("sleep")
            .arg("600")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .process_group(0)
            .spawn()
            .map_err(|err| Error::Boot(format!("fake process: {err}")))
    }
}

async fn serve_api(fake: Arc<FakeVmm>, mut stream: UnixStream) {
    let mut received = Vec::new();
    let mut chunk = [0_u8; 2048];
    let (path, body) = loop {
        let Ok(read) = stream.read(&mut chunk).await else {
            return;
        };
        if read == 0 {
            return;
        }
        received.extend_from_slice(&chunk[..read]);
        let Some(end) = received.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&received[..end]).into_owned();
        let length = head
            .lines()
            .find_map(|line| line.strip_prefix("Content-Length: "))
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        if received.len() < end + 4 + length {
            continue;
        }
        let path = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or_default()
            .to_owned();
        break (path, received[end + 4..end + 4 + length].to_vec());
    };
    fake.puts.lock().unwrap().push((path.clone(), body.clone()));
    if fake.fail_on == Some(path.as_str()) {
        let _ = stream
            .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 13\r\n\r\n{\"fault\":\"x\"}")
            .await;
        return;
    }
    if path == "/vsock"
        && fake.agent != AgentMode::Absent
        && let Ok(vsock) = serde_json::from_slice::<Vsock>(&body)
        && let Ok(listener) = UnixListener::bind(PathBuf::from(vsock.uds_path))
    {
        let agent = Arc::clone(&fake);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = agent.stopped.cancelled() => return,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { return };
                        tokio::spawn(serve_vsock(agent.agent, stream));
                    }
                }
            }
        });
    }
    let _ = stream
        .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n")
        .await;
}

async fn serve_vsock(mode: AgentMode, stream: UnixStream) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).await.is_err() {
        return;
    }
    if mode == AgentMode::Refuses || !line.starts_with("CONNECT ") {
        let _ = reader.get_mut().write_all(b"REJECTED 10000\n").await;
        return;
    }
    if reader.get_mut().write_all(b"OK 1\n").await.is_err() {
        return;
    }
    let mut request = String::new();
    if reader.read_line(&mut request).await.unwrap_or(0) == 0 {
        return;
    }
    let Ok(request) = serde_json::from_str::<serde_json::Value>(&request) else {
        return;
    };
    let tool = request["tool_name"].as_str().unwrap_or_default();
    let response = serde_json::to_vec(&fb_agent::agent::Response {
        output: format!("fake-agent:{tool}"),
        is_error: false,
        duration_ms: 1,
    })
    .unwrap_or_default();
    let _ = reader.get_mut().write_all(&response).await;
}
