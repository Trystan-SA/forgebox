use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::watch;

use super::Progress;
use crate::Error;

const MAX_HEAD: usize = 16 * 1024;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct MachineConfig {
    pub vcpu_count: u32,
    pub mem_size_mib: u32,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct BootSource {
    pub kernel_image_path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub boot_args: String,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Drive {
    pub drive_id: String,
    pub path_on_host: String,
    pub is_root_device: bool,
    pub is_read_only: bool,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Vsock {
    pub guest_cid: u32,
    pub uds_path: String,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Action {
    pub action_type: String,
}

pub(crate) struct Client {
    socket: PathBuf,
}

impl Client {
    pub(crate) fn new(socket: &Path) -> Self {
        Self {
            socket: socket.to_owned(),
        }
    }

    pub(crate) async fn machine_config(&self, body: &MachineConfig) -> Result<(), Error> {
        self.put("/machine-config", body).await
    }

    pub(crate) async fn boot_source(&self, body: &BootSource) -> Result<(), Error> {
        self.put("/boot-source", body).await
    }

    pub(crate) async fn drive(&self, body: &Drive) -> Result<(), Error> {
        self.put(&format!("/drives/{}", body.drive_id), body).await
    }

    pub(crate) async fn vsock(&self, body: &Vsock) -> Result<(), Error> {
        self.put("/vsock", body).await
    }

    pub(crate) async fn start_instance(&self) -> Result<(), Error> {
        self.put(
            "/actions",
            &Action {
                action_type: "InstanceStart".to_owned(),
            },
        )
        .await
    }

    async fn put<T: Serialize + Sync>(&self, path: &str, body: &T) -> Result<(), Error> {
        let payload =
            serde_json::to_vec(body).map_err(|err| Error::Boot(format!("encode {path}: {err}")))?;
        let mut stream = UnixStream::connect(&self.socket)
            .await
            .map_err(|err| Error::Boot(format!("PUT {path}: {err}")))?;
        let head = format!(
            "PUT {path} HTTP/1.1\r\nHost: firecracker\r\nContent-Type: application/json\r\nAccept: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            payload.len()
        );
        let sent = async {
            stream.write_all(head.as_bytes()).await?;
            stream.write_all(&payload).await?;
            stream.flush().await
        };
        sent.await
            .map_err(|err| Error::Boot(format!("PUT {path}: {err}")))?;
        let (status, answer) = read_response(&mut stream)
            .await
            .map_err(|err| Error::Boot(format!("PUT {path}: {err}")))?;
        if status >= 300 {
            return Err(Error::Api {
                status,
                body: answer.trim().to_owned(),
            });
        }
        Ok(())
    }
}

async fn read_response(stream: &mut UnixStream) -> std::io::Result<(u16, String)> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 1024];
    let end = loop {
        if let Some(end) = find_head_end(&buffer) {
            break end;
        }
        if buffer.len() > MAX_HEAD {
            return Err(invalid("response head too large"));
        }
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Err(invalid("connection closed before the response head"));
        }
        buffer.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&buffer[..end]).into_owned();
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| invalid("no status line"))?;
    let length = match head
        .lines()
        .skip(1)
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"))
    {
        None => 0,
        Some((_, value)) => value.trim().parse::<usize>().map_err(|err| {
            invalid(&format!(
                "Content-Length {:?} is not a length: {err}",
                value.trim()
            ))
        })?,
    };
    let mut body = buffer[end + 4..].to_vec();
    while body.len() < length {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            let text = format!(
                "{} [connection closed after {} of {length} body bytes]",
                String::from_utf8_lossy(&body),
                body.len()
            );
            return Ok((status, text));
        }
        body.extend_from_slice(&chunk[..read]);
    }
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
}

fn find_head_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

fn invalid(message: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message)
}

pub(crate) async fn wait_for_socket(
    path: &Path,
    interval: Duration,
    progress: &watch::Sender<Progress>,
) {
    while let Err(err) = UnixStream::connect(path).await {
        Progress::failed_attempt(progress, format!("connect {}: {err}", path.display()));
        tokio::time::sleep(interval).await;
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;
    use tokio::net::UnixListener;

    use super::*;

    async fn serve_once(listener: UnixListener, answer: &'static str) -> Vec<u8> {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut received = Vec::new();
        let mut chunk = [0_u8; 1024];
        loop {
            let read = stream.read(&mut chunk).await.unwrap();
            received.extend_from_slice(&chunk[..read]);
            if let Some(end) = find_head_end(&received) {
                let head = String::from_utf8_lossy(&received[..end]).into_owned();
                let length = head
                    .lines()
                    .find_map(|line| line.strip_prefix("Content-Length: "))
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(0);
                if received.len() >= end + 4 + length {
                    break;
                }
            }
        }
        stream.write_all(answer.as_bytes()).await.unwrap();
        received
    }

    fn socket() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::Builder::new().prefix("ebx-").tempdir().unwrap();
        let path = dir.path().join("api.sock");
        (dir, path)
    }

    #[rstest]
    #[case(json!(MachineConfig { vcpu_count: 2, mem_size_mib: 256 }), json!({"vcpu_count": 2, "mem_size_mib": 256}))]
    #[case(json!(BootSource { kernel_image_path: "/k".into(), boot_args: "a b".into() }), json!({"kernel_image_path": "/k", "boot_args": "a b"}))]
    #[case(json!(BootSource { kernel_image_path: "/k".into(), boot_args: String::new() }), json!({"kernel_image_path": "/k"}))]
    #[case(json!(Drive { drive_id: "rootfs".into(), path_on_host: "/r".into(), is_root_device: true, is_read_only: true }), json!({"drive_id": "rootfs", "path_on_host": "/r", "is_root_device": true, "is_read_only": true}))]
    #[case(json!(Vsock { guest_cid: 3, uds_path: "/v".into() }), json!({"guest_cid": 3, "uds_path": "/v"}))]
    #[case(json!(Action { action_type: "InstanceStart".into() }), json!({"action_type": "InstanceStart"}))]
    fn a_body_has_the_shape_firecracker_expects(
        #[case] body: serde_json::Value,
        #[case] expected: serde_json::Value,
    ) {
        assert_eq!(body, expected);
    }

    #[tokio::test]
    async fn a_put_sends_the_path_the_headers_and_the_json_body() {
        let (_dir, path) = socket();
        let listener = UnixListener::bind(&path).unwrap();
        let server = tokio::spawn(serve_once(
            listener,
            "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n",
        ));
        Client::new(&path)
            .drive(&Drive {
                drive_id: "rootfs".into(),
                path_on_host: "/r".into(),
                is_root_device: true,
                is_read_only: false,
            })
            .await
            .unwrap();
        let received = String::from_utf8(server.await.unwrap()).unwrap();
        assert!(
            received.starts_with("PUT /drives/rootfs HTTP/1.1\r\n"),
            "{received}"
        );
        assert!(
            received.contains("Content-Type: application/json"),
            "{received}"
        );
        assert!(received.ends_with(r#""is_read_only":false}"#), "{received}");
    }

    #[rstest]
    #[case(
        "HTTP/1.1 400 Bad Request\r\nContent-Length: 11\r\n\r\n{\"fault\":1}",
        400,
        "{\"fault\":1}"
    )]
    #[case(
        "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 4\r\n\r\nboom\n",
        500,
        "boom"
    )]
    #[tokio::test]
    async fn a_status_of_300_or_more_is_an_api_error_with_its_body(
        #[case] answer: &'static str,
        #[case] status: u16,
        #[case] body: &str,
    ) {
        let (_dir, path) = socket();
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(serve_once(listener, answer));
        let err = Client::new(&path).start_instance().await.unwrap_err();
        assert!(
            matches!(&err, Error::Api { status: s, body: b } if *s == status && b == body),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn a_response_is_complete_at_its_content_length_without_waiting_for_the_close() {
        let (_dir, path) = socket();
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut chunk = [0_u8; 4096];
            let _ = stream.read(&mut chunk).await.unwrap();
            stream
                .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        tokio::time::timeout(
            Duration::from_secs(5),
            Client::new(&path).vsock(&Vsock {
                guest_cid: 3,
                uds_path: "/v".into(),
            }),
        )
        .await
        .unwrap()
        .unwrap();
    }

    #[tokio::test]
    async fn waiting_for_a_socket_returns_once_it_accepts() {
        let (_dir, path) = socket();
        let bind = path.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            let listener = UnixListener::bind(&bind).unwrap();
            let _ = listener.accept().await;
        });
        let (progress, _seen) = watch::channel(Progress::waiting("the socket"));
        tokio::time::timeout(
            Duration::from_secs(5),
            wait_for_socket(&path, Duration::from_millis(10), &progress),
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn waiting_for_a_socket_keeps_the_error_of_the_last_attempt() {
        let (_dir, path) = socket();
        let (progress, seen) = watch::channel(Progress::waiting("the socket"));
        let waited = tokio::time::timeout(
            Duration::from_millis(100),
            wait_for_socket(&path, Duration::from_millis(10), &progress),
        )
        .await;
        assert!(waited.is_err());
        let last = seen.borrow().last_error.clone().unwrap();
        assert!(
            last.starts_with(&format!("connect {}: ", path.display())),
            "{last}"
        );
        assert!(last.contains("No such file or directory"), "{last}");
    }

    #[rstest]
    #[case::unparsable_length(
        "HTTP/1.1 400 Bad Request\r\nContent-Length: ten\r\n\r\n{}",
        "Content-Length \"ten\" is not a length"
    )]
    #[case::body_cut_short(
        "HTTP/1.1 400 Bad Request\r\nContent-Length: 50\r\n\r\nshort",
        "short [connection closed after 5 of 50 body bytes]"
    )]
    #[tokio::test]
    async fn a_malformed_answer_names_what_is_wrong(
        #[case] answer: &'static str,
        #[case] expected: &str,
    ) {
        let (_dir, path) = socket();
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(serve_once(listener, answer));
        let err = Client::new(&path).start_instance().await.unwrap_err();
        assert!(err.to_string().contains(expected), "{err}");
    }
}
