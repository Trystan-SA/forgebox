use std::io::{Read, Write};
use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use fb_workbench::{Error, Terminal, TerminalSize};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use tokio::sync::mpsc;

const CHUNK: usize = 4096;
const BUFFERED: usize = 64;
const WINCH_AGAIN: std::time::Duration = std::time::Duration::from_secs(1);
const EXIT_POLL: std::time::Duration = std::time::Duration::from_millis(50);
const EXIT_POLLS: u32 = 40;
const EIO: i32 = 5;

fn size(size: TerminalSize) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

async fn winch(pid: u32) {
    let signalled = tokio::process::Command::new("kill")
        .args(["-s", "WINCH", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await;
    match signalled {
        Ok(status) if status.success() => {}
        Ok(status) => {
            tracing::debug!(pid, %status, "terminal: SIGWINCH not delivered, the process is gone");
        }
        Err(err) => {
            tracing::warn!(pid, error = %err, "terminal: kill did not start, SIGWINCH not sent")
        }
    }
}

fn input_closed(cause: Option<&String>) -> Error {
    let cause = cause.map_or("its writer has stopped", String::as_str);
    Error::Backend(format!("the terminal no longer accepts input: {cause}"))
}

fn is_end_of_pty(err: &std::io::Error) -> bool {
    err.raw_os_error() == Some(EIO)
}

pub struct PtyTerminal {
    master: Box<dyn MasterPty + Send>,
    input: mpsc::Sender<Vec<u8>>,
    closed: Arc<OnceLock<String>>,
    child: Box<dyn Child + Send + Sync>,
    pid: Option<u32>,
    output: mpsc::Receiver<Result<Vec<u8>, String>>,
}

impl PtyTerminal {
    pub fn open(
        program: &str,
        args: &[String],
        env: &[(String, String)],
        window: TerminalSize,
    ) -> Result<Self, Error> {
        let pair = native_pty_system()
            .openpty(size(window))
            .map_err(|err| Error::Backend(format!("open a pseudo-terminal: {err:#}")))?;
        let mut command = CommandBuilder::new(program);
        command.args(args);
        for (name, value) in env {
            command.env(name, value);
        }
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|err| Error::Backend(format!("start {program} in a terminal: {err:#}")))?;
        let pid = child.process_id();
        drop(pair.slave);
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|err| Error::Backend(format!("read the terminal of {program}: {err:#}")))?;
        let mut writer = pair.master.take_writer().map_err(|err| {
            Error::Backend(format!("write to the terminal of {program}: {err:#}"))
        })?;
        let (input, mut pending) = mpsc::channel::<Vec<u8>>(BUFFERED);
        let closed = Arc::new(OnceLock::new());
        let cause = Arc::clone(&closed);
        std::thread::spawn(move || {
            while let Some(bytes) = pending.blocking_recv() {
                if let Err(err) = writer.write_all(&bytes).and_then(|()| writer.flush()) {
                    tracing::debug!(pid, error = %err, "terminal: writing to the terminal failed, input closed");
                    cause.get_or_init(|| format!("writing to the terminal failed: {err}"));
                    break;
                }
            }
        });
        let (sender, output) = mpsc::channel(BUFFERED);
        std::thread::spawn(move || {
            let mut buffer = [0u8; CHUNK];
            loop {
                let chunk = match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => Ok(buffer[..read].to_vec()),
                    Err(err) if is_end_of_pty(&err) => break,
                    Err(err) => Err(format!("reading from the terminal failed: {err}")),
                };
                let failed = chunk.is_err();
                if sender.blocking_send(chunk).is_err() || failed {
                    break;
                }
            }
        });
        Ok(Self {
            master: pair.master,
            input,
            closed,
            child,
            pid,
            output,
        })
    }
}

impl Drop for PtyTerminal {
    fn drop(&mut self) {
        match self.child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => {}
            Err(err) => {
                tracing::debug!(pid = self.pid, error = %err, "terminal: exit status unreadable, killing the process");
            }
        }
        if let Err(err) = self.child.kill() {
            tracing::warn!(pid = self.pid, error = %err, "terminal: the process could not be killed");
        }
    }
}

#[async_trait]
impl Terminal for PtyTerminal {
    async fn read(&mut self) -> Result<Option<Vec<u8>>, Error> {
        self.output.recv().await.transpose().map_err(Error::Backend)
    }

    async fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let sent = self.input.send(bytes.to_vec()).await;
        sent.map_err(|_closed| input_closed(self.closed.get()))
    }

    async fn resize(&mut self, window: TerminalSize) -> Result<(), Error> {
        self.master.resize(size(window)).map_err(|err| {
            Error::Backend(format!(
                "resize the terminal to {}x{}: {err:#}",
                window.cols, window.rows
            ))
        })?;
        if let Some(pid) = self.pid {
            tokio::spawn(async move {
                winch(pid).await;
                tokio::time::sleep(WINCH_AGAIN).await;
                winch(pid).await;
            });
        }
        Ok(())
    }

    async fn wait(&mut self) -> Result<i32, Error> {
        for _ in 0..EXIT_POLLS {
            let status = self.child.try_wait().map_err(|err| {
                Error::Backend(format!(
                    "read the exit status of the terminal's program: {err}"
                ))
            })?;
            if let Some(status) = status {
                return Ok(i32::try_from(status.exit_code()).unwrap_or(i32::MAX));
            }
            tokio::time::sleep(EXIT_POLL).await;
        }
        Ok(-1)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    async fn read_until(terminal: &mut PtyTerminal, needle: &str) -> String {
        let mut seen = String::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while !seen.contains(needle) && tokio::time::Instant::now() < deadline {
            if let Ok(Ok(Some(bytes))) =
                tokio::time::timeout(Duration::from_millis(500), terminal.read()).await
            {
                seen.push_str(&String::from_utf8_lossy(&bytes));
            }
        }
        seen
    }

    #[tokio::test]
    async fn what_is_written_reaches_the_program_and_its_echo_comes_back() {
        let mut terminal = PtyTerminal::open("cat", &[], &[], TerminalSize::default()).unwrap();
        terminal.write(b"hello\n").await.unwrap();
        let seen = read_until(&mut terminal, "hello").await;
        assert!(seen.contains("hello"), "{seen}");
    }

    #[tokio::test]
    async fn a_burst_of_writes_arrives_in_order_without_blocking_the_caller() {
        let mut terminal = PtyTerminal::open("cat", &[], &[], TerminalSize::default()).unwrap();
        for n in 0..200 {
            terminal
                .write(format!("line{n}\n").as_bytes())
                .await
                .unwrap();
        }
        let seen = read_until(&mut terminal, "line199").await;
        assert!(seen.contains("line0"), "{seen}");
        assert!(seen.contains("line199"), "{seen}");
    }

    #[rstest::rstest]
    #[case::missing_program("/nonexistent/fb-cli", "start /nonexistent/fb-cli in a terminal: ")]
    fn a_program_that_cannot_start_is_named_with_the_cause(
        #[case] program: &str,
        #[case] expected: &str,
    ) {
        let err = PtyTerminal::open(program, &[], &[], TerminalSize::default())
            .err()
            .unwrap()
            .to_string();
        assert!(err.starts_with(expected), "{err}");
        assert!(err.len() > expected.len(), "{err}");
    }

    #[tokio::test]
    async fn a_program_that_ends_closes_its_output_without_an_error() {
        let args = ["-c".to_owned(), "echo bye".to_owned()];
        let mut terminal = PtyTerminal::open("sh", &args, &[], TerminalSize::default()).unwrap();
        let mut seen = String::new();
        let ended = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match terminal.read().await {
                    Ok(Some(bytes)) => seen.push_str(&String::from_utf8_lossy(&bytes)),
                    Ok(None) => return Ok(()),
                    Err(err) => return Err(err.to_string()),
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(ended, Ok(()));
        assert!(seen.contains("bye"), "{seen}");
    }
}
