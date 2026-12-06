use std::io::{Read, Write};

use async_trait::async_trait;
use fb_workbench::{Error, Terminal, TerminalSize};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use tokio::sync::mpsc;

const CHUNK: usize = 4096;
const BUFFERED: usize = 64;
const WINCH_AGAIN: std::time::Duration = std::time::Duration::from_secs(1);
const EXIT_POLL: std::time::Duration = std::time::Duration::from_millis(50);
const EXIT_POLLS: u32 = 40;

fn backend(err: impl std::fmt::Display) -> Error {
    Error::Backend(err.to_string())
}

fn size(size: TerminalSize) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

async fn winch(pid: u32) {
    let _ = tokio::process::Command::new("kill")
        .args(["-s", "WINCH", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await;
}

pub struct PtyTerminal {
    master: Box<dyn MasterPty + Send>,
    input: mpsc::Sender<Vec<u8>>,
    child: Box<dyn Child + Send + Sync>,
    pid: Option<u32>,
    output: mpsc::Receiver<Vec<u8>>,
}

impl PtyTerminal {
    pub fn open(
        program: &str,
        args: &[String],
        env: &[(String, String)],
        window: TerminalSize,
    ) -> Result<Self, Error> {
        let pair = native_pty_system().openpty(size(window)).map_err(backend)?;
        let mut command = CommandBuilder::new(program);
        command.args(args);
        for (name, value) in env {
            command.env(name, value);
        }
        let child = pair.slave.spawn_command(command).map_err(backend)?;
        let pid = child.process_id();
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(backend)?;
        let mut writer = pair.master.take_writer().map_err(backend)?;
        let (input, mut pending) = mpsc::channel::<Vec<u8>>(BUFFERED);
        std::thread::spawn(move || {
            while let Some(bytes) = pending.blocking_recv() {
                if writer
                    .write_all(&bytes)
                    .and_then(|()| writer.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        let (sender, output) = mpsc::channel(BUFFERED);
        std::thread::spawn(move || {
            let mut buffer = [0u8; CHUNK];
            while let Ok(read) = reader.read(&mut buffer) {
                if read == 0 || sender.blocking_send(buffer[..read].to_vec()).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            master: pair.master,
            input,
            child,
            pid,
            output,
        })
    }
}

impl Drop for PtyTerminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

#[async_trait]
impl Terminal for PtyTerminal {
    async fn read(&mut self) -> Result<Option<Vec<u8>>, Error> {
        Ok(self.output.recv().await)
    }

    async fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.input
            .send(bytes.to_vec())
            .await
            .map_err(|_| Error::Backend("the terminal no longer accepts input".into()))
    }

    async fn resize(&mut self, window: TerminalSize) -> Result<(), Error> {
        self.master.resize(size(window)).map_err(backend)?;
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
            if let Some(status) = self.child.try_wait().map_err(backend)? {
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
}
