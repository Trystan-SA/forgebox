//! `bash` tool: runs a shell command with `bash -c`.

use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tracing::warn;

use super::{CancellationToken, Tool, ToolError, ToolResult, parse_input};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// Executes shell commands inside the VM.
#[derive(Debug, Default, Clone, Copy)]
pub struct BashTool;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Input {
    command: String,
    /// Seconds.
    timeout: i64,
}

/// Captured outcome of a finished (or killed) child process.
pub(crate) struct Captured {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// Exit code; `-1` when killed by a signal or never started (Go's `ExitCode()`).
    pub code: i32,
    /// Whether the process started and exited with status 0.
    pub success: bool,
}

async fn read_all<R: AsyncRead + Unpin>(mut reader: R) -> Vec<u8> {
    let mut buf = Vec::new();
    if let Err(err) = reader.read_to_end(&mut buf).await {
        warn!(error = %err, "failed to read child output");
    }
    buf
}

/// Runs `cmd`, capturing stdout and stderr; kills the child when `ctx` is cancelled.
pub(crate) async fn run_captured(mut cmd: Command, ctx: &CancellationToken) -> Captured {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            warn!(error = %err, "failed to start command");
            return Captured {
                stdout: Vec::new(),
                stderr: Vec::new(),
                code: -1,
                success: false,
            };
        }
    };
    let stdout = child.stdout.take().map(|s| tokio::spawn(read_all(s)));
    let stderr = child.stderr.take().map(|s| tokio::spawn(read_all(s)));

    let status = tokio::select! {
        status = child.wait() => status,
        () = ctx.cancelled() => {
            if let Err(err) = child.kill().await {
                warn!(error = %err, "failed to kill command");
            }
            child.wait().await
        }
    };
    let (code, success) = match status {
        Ok(status) => (status.code().unwrap_or(-1), status.success()),
        Err(err) => {
            warn!(error = %err, "failed to wait for command");
            (-1, false)
        }
    };
    Captured {
        stdout: join_output(stdout).await,
        stderr: join_output(stderr).await,
        code,
        success,
    }
}

async fn join_output(handle: Option<tokio::task::JoinHandle<Vec<u8>>>) -> Vec<u8> {
    match handle {
        Some(handle) => handle.await.unwrap_or_else(|err| {
            warn!(error = %err, "output reader failed");
            Vec::new()
        }),
        None => Vec::new(),
    }
}

#[async_trait]
impl Tool for BashTool {
    fn name(&self) -> &str {
        "bash"
    }

    async fn execute(
        &self,
        ctx: &CancellationToken,
        input: &[u8],
    ) -> Result<ToolResult, ToolError> {
        let input: Input = parse_input(input)?;
        if input.command.is_empty() {
            return Ok(ToolResult::error("command is required"));
        }
        let timeout = u64::try_from(input.timeout)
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
        let mut cmd = Command::new("bash");
        cmd.arg("-c").arg(&input.command);
        let captured = run_captured(cmd, &exec_ctx).await;
        timer.abort();

        let mut output = String::from_utf8_lossy(&captured.stdout).into_owned();
        if !captured.stderr.is_empty() {
            output.push('\n');
            output.push_str(&String::from_utf8_lossy(&captured.stderr));
        }
        if !captured.success {
            return Ok(ToolResult::error(format!(
                "exit code {}\n{output}",
                captured.code
            )));
        }
        Ok(ToolResult::ok(output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn run(input: &str) -> ToolResult {
        BashTool
            .execute(&CancellationToken::new(), input.as_bytes())
            .await
            .expect("execute")
    }

    #[test]
    fn name() {
        assert_eq!(BashTool.name(), "bash");
    }

    #[tokio::test]
    async fn empty_command_is_error() {
        let res = run(r#"{"command":""}"#).await;
        assert!(res.is_error);
        assert_eq!(res.content, "command is required");
    }

    #[tokio::test]
    async fn invalid_json_is_hard_error() {
        let err = BashTool
            .execute(&CancellationToken::new(), b"{bad")
            .await
            .expect_err("must fail");
        assert!(err.to_string().starts_with("invalid input: "));
    }

    #[tokio::test]
    async fn success_returns_stdout() {
        let res = run(r#"{"command":"echo hello"}"#).await;
        assert!(!res.is_error);
        assert_eq!(res.content, "hello\n");
    }

    #[tokio::test]
    async fn stderr_is_appended_after_newline() {
        let res = run(r#"{"command":"echo out; echo err >&2"}"#).await;
        assert!(!res.is_error);
        assert_eq!(res.content, "out\n\nerr\n");
    }

    #[tokio::test]
    async fn nonzero_exit_reports_code() {
        let res = run(r#"{"command":"echo boom; exit 3"}"#).await;
        assert!(res.is_error);
        assert_eq!(res.content, "exit code 3\nboom\n");
    }

    #[tokio::test]
    async fn timeout_kills_child() {
        let started = std::time::Instant::now();
        let res = run(r#"{"command":"echo start; sleep 30","timeout":1}"#).await;
        assert!(res.is_error);
        assert_eq!(res.content, "exit code -1\nstart\n");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[tokio::test]
    async fn cancellation_kills_child() {
        let ctx = CancellationToken::new();
        let canceller = ctx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            canceller.cancel();
        });
        let res = BashTool
            .execute(&ctx, br#"{"command":"sleep 30"}"#)
            .await
            .expect("execute");
        assert!(res.is_error);
        assert!(res.content.starts_with("exit code -1"));
    }
}
