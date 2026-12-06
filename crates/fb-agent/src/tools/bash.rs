use std::os::unix::process::ExitStatusExt;
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tracing::warn;

use super::{CancellationToken, Tool, ToolError, ToolResult, parse_input};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Default, Clone, Copy)]
pub struct BashTool;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Input {
    command: String,
    timeout: i64,
}

pub(crate) struct Captured {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub code: i32,
    pub success: bool,
    pub killed: bool,
    pub problems: Vec<String>,
}

type Collected = (Vec<u8>, Option<String>);

async fn read_all<R: AsyncRead + Unpin>(stream: &'static str, mut reader: R) -> Collected {
    let mut buf = Vec::new();
    match reader.read_to_end(&mut buf).await {
        Ok(_) => (buf, None),
        Err(err) => {
            warn!(stream, error = %err, "failed to read child output");
            let problem = format!("reading {stream} failed after {} bytes: {err}", buf.len());
            (buf, Some(problem))
        }
    }
}

pub(crate) async fn run_captured(mut cmd: Command, ctx: &CancellationToken) -> Captured {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let program = cmd.as_std().get_program().to_string_lossy().into_owned();
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            warn!(program = %program, error = %err, "failed to start command");
            return Captured {
                stdout: Vec::new(),
                stderr: Vec::new(),
                code: -1,
                success: false,
                killed: false,
                problems: vec![format!("{program} could not start: {err}")],
            };
        }
    };
    let stdout = child
        .stdout
        .take()
        .map(|s| tokio::spawn(read_all("stdout", s)));
    let stderr = child
        .stderr
        .take()
        .map(|s| tokio::spawn(read_all("stderr", s)));

    let mut problems = Vec::new();
    let mut killed = false;
    let status = tokio::select! {
        status = child.wait() => status,
        () = ctx.cancelled() => {
            killed = true;
            if let Err(err) = child.kill().await {
                warn!(program = %program, error = %err, "failed to kill command");
                problems.push(format!("killing {program} failed: {err}"));
            }
            child.wait().await
        }
    };
    let (code, success) = match status {
        Ok(status) => {
            if let Some(signal) = status.signal().filter(|_| !killed) {
                problems.push(format!("killed by signal {signal}"));
            }
            (status.code().unwrap_or(-1), status.success())
        }
        Err(err) => {
            warn!(program = %program, error = %err, "failed to wait for command");
            problems.push(format!("waiting for {program} failed: {err}"));
            (-1, false)
        }
    };
    let (stdout, stdout_problem) = join_output("stdout", stdout).await;
    let (stderr, stderr_problem) = join_output("stderr", stderr).await;
    problems.extend(stdout_problem);
    problems.extend(stderr_problem);
    Captured {
        stdout,
        stderr,
        code,
        success,
        killed,
        problems,
    }
}

async fn join_output(
    stream: &'static str,
    handle: Option<tokio::task::JoinHandle<Collected>>,
) -> Collected {
    match handle {
        Some(handle) => handle.await.unwrap_or_else(|err| {
            warn!(stream, error = %err, "output reader failed");
            (
                Vec::new(),
                Some(format!("the {stream} reader stopped: {err}")),
            )
        }),
        None => (Vec::new(), None),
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
        let mut reasons = Vec::new();
        if captured.killed {
            reasons.push(if ctx.is_cancelled() {
                "cancelled, the command was killed".to_owned()
            } else {
                format!(
                    "timed out after {} s, the command was killed",
                    timeout.as_secs()
                )
            });
        }
        reasons.extend(captured.problems);
        let reasons = reasons.join("; ");
        if !captured.success {
            let reasons = if reasons.is_empty() {
                reasons
            } else {
                format!(" ({reasons})")
            };
            return Ok(ToolResult::error(format!(
                "exit code {}{reasons}\n{output}",
                captured.code
            )));
        }
        if !reasons.is_empty() {
            output.push_str("\n[");
            output.push_str(&reasons);
            output.push(']');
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
        assert_eq!(
            res.content,
            "exit code -1 (timed out after 1 s, the command was killed)\nstart\n"
        );
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[rstest::rstest]
    #[case::exit_code(r#"{"command":"echo boom; exit 3"}"#, "exit code 3\nboom\n")]
    #[case::signal(
        r#"{"command":"echo going; kill -TERM $$"}"#,
        "exit code -1 (killed by signal 15)\ngoing\n"
    )]
    #[case::timeout(
        r#"{"command":"sleep 30","timeout":1}"#,
        "exit code -1 (timed out after 1 s, the command was killed)\n"
    )]
    #[tokio::test]
    async fn a_failed_command_says_why_it_ended(#[case] input: &str, #[case] expected: &str) {
        let res = run(input).await;
        assert!(res.is_error);
        assert_eq!(res.content, expected);
    }

    #[rstest::rstest]
    #[case::missing_program("/nonexistent/fb-agent-program")]
    #[tokio::test]
    async fn a_program_that_cannot_start_is_named_with_the_os_error(#[case] program: &str) {
        let captured = run_captured(Command::new(program), &CancellationToken::new()).await;
        assert!(!captured.success);
        assert_eq!(captured.code, -1);
        assert_eq!(captured.problems.len(), 1, "{:?}", captured.problems);
        assert!(
            captured.problems[0].starts_with(&format!("{program} could not start: ")),
            "{:?}",
            captured.problems
        );
        assert!(
            captured.problems[0].contains("No such file or directory"),
            "{:?}",
            captured.problems
        );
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
        assert!(
            res.content
                .starts_with("exit code -1 (cancelled, the command was killed)\n"),
            "{}",
            res.content
        );
    }
}
