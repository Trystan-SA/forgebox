use std::collections::HashMap;
use std::sync::Arc;

use fb_storage::workbench::Session;
use fb_workbench::{Connections, Sandbox, State, Terminal, TerminalSize};
use tokio::sync::{Mutex, broadcast, mpsc, oneshot};

pub const REPLAY: usize = 64 * 1024;
const COMMANDS: usize = 64;
const BROADCAST: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    Data(Vec<u8>),
    Exit(i32),
}

pub enum Command {
    Attach(oneshot::Sender<Attachment>),
    Input(Vec<u8>),
    Resize(TerminalSize),
}

#[derive(Clone)]
pub struct Control {
    commands: mpsc::Sender<Command>,
}

impl Control {
    #[must_use]
    pub fn detached() -> (Self, mpsc::Receiver<Command>) {
        let (commands, inbox) = mpsc::channel(COMMANDS);
        (Self { commands }, inbox)
    }

    pub async fn input(&self, bytes: Vec<u8>) {
        if self.commands.send(Command::Input(bytes)).await.is_err() {
            tracing::debug!("terminal: input after the terminal ended, dropped");
        }
    }

    pub async fn resize(&self, size: TerminalSize) {
        if self.commands.send(Command::Resize(size)).await.is_err() {
            tracing::debug!("terminal: resize after the terminal ended, dropped");
        }
    }
}

pub struct Attachment {
    pub replay: Vec<u8>,
    pub output: broadcast::Receiver<Output>,
    pub control: Control,
}

#[derive(Debug, thiserror::Error)]
pub enum AttachError {
    #[error("terminal not available")]
    NotAvailable,
    #[error("no connection for the agent")]
    NoConnection,
    #[error("terminal: {0}")]
    Backend(#[from] fb_workbench::Error),
}

type Live = Arc<Mutex<HashMap<String, mpsc::Sender<Command>>>>;

pub struct Terminals {
    sandbox: Arc<dyn Sandbox>,
    connections: Arc<dyn Connections>,
    live: Live,
}

impl Terminals {
    #[must_use]
    pub fn new(sandbox: Arc<dyn Sandbox>, connections: Arc<dyn Connections>) -> Self {
        Self {
            sandbox,
            connections,
            live: Live::default(),
        }
    }

    pub async fn attach(&self, session: &Session) -> Result<Attachment, AttachError> {
        if session.state != State::Ready || session.sandbox_id.is_empty() {
            return Err(AttachError::NotAvailable);
        }
        let mut live = self.live.lock().await;
        if let Some(commands) = live.get(&session.id) {
            if let Some(attachment) = request(commands).await {
                return Ok(attachment);
            }
            live.remove(&session.id);
        }
        let token = self
            .connections
            .token(session.agent, &session.created_by)
            .await?
            .ok_or(AttachError::NoConnection)?;
        let env = [(
            session.agent.token_variable().to_owned(),
            token.expose().to_owned(),
        )];
        let terminal = self
            .sandbox
            .open_terminal(
                &session.sandbox_id,
                session.agent.command(),
                &env,
                TerminalSize::default(),
            )
            .await?;
        let (commands, inbox) = mpsc::channel(COMMANDS);
        tokio::spawn(run(
            session.id.clone(),
            terminal,
            inbox,
            commands.clone(),
            Arc::clone(&self.live),
        ));
        live.insert(session.id.clone(), commands.clone());
        request(&commands).await.ok_or(AttachError::NotAvailable)
    }
}

async fn request(commands: &mpsc::Sender<Command>) -> Option<Attachment> {
    let (reply, answer) = oneshot::channel();
    commands.send(Command::Attach(reply)).await.ok()?;
    answer.await.ok()
}

fn remember(replay: &mut Vec<u8>, bytes: &[u8]) {
    replay.extend_from_slice(bytes);
    if replay.len() > REPLAY {
        replay.drain(..replay.len() - REPLAY);
    }
}

async fn run(
    session_id: String,
    mut terminal: Box<dyn Terminal>,
    mut inbox: mpsc::Receiver<Command>,
    commands: mpsc::Sender<Command>,
    live: Live,
) {
    let (output, _) = broadcast::channel(BROADCAST);
    let mut replay = Vec::new();
    loop {
        tokio::select! {
            read = terminal.read() => match read {
                Ok(Some(bytes)) => {
                    remember(&mut replay, &bytes);
                    if output.send(Output::Data(bytes)).is_err() {
                        tracing::trace!(session = %session_id, "terminal: no client attached, output kept for the replay");
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    tracing::warn!(session = %session_id, error = %err, "terminal: read failed, closing the terminal");
                    break;
                }
            },
            command = inbox.recv() => match command {
                Some(Command::Attach(reply)) => {
                    let attachment = Attachment {
                        replay: replay.clone(),
                        output: output.subscribe(),
                        control: Control { commands: commands.clone() },
                    };
                    if reply.send(attachment).is_err() {
                        tracing::debug!(session = %session_id, "terminal: the client gave up attaching");
                    }
                }
                Some(Command::Input(bytes)) => {
                    if let Err(err) = terminal.write(&bytes).await {
                        tracing::warn!(session = %session_id, error = %err, "terminal: write failed");
                    }
                }
                Some(Command::Resize(size)) => {
                    if let Err(err) = terminal.resize(size).await {
                        tracing::warn!(session = %session_id, error = %err, "terminal: resize failed");
                    }
                }
                None => break,
            },
        }
    }
    drop(inbox);
    let code = match terminal.wait().await {
        Ok(code) => code,
        Err(err) => {
            tracing::warn!(session = %session_id, error = %err, "terminal: exit status unknown, reporting -1");
            -1
        }
    };
    {
        let mut held = live.lock().await;
        if held
            .get(&session_id)
            .is_some_and(|sender| sender.same_channel(&commands))
        {
            held.remove(&session_id);
        }
    }
    if output.send(Output::Exit(code)).is_err() {
        tracing::debug!(session = %session_id, code, "terminal: ended with no client attached");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex as StdMutex;
    use std::time::Duration;

    use async_trait::async_trait;
    use chrono::{DateTime, Utc};
    use fb_workbench::{Agent, Error as WbError, MockConnections, MockSandbox, Terminal, Token};

    use super::*;

    fn session(state: State, sandbox_id: &str) -> Session {
        let at = DateTime::<Utc>::from_timestamp(1_700_000_000, 0).unwrap();
        let mut session = Session::starting("s1", "u1", Agent::Copilot, "ana", at);
        session.state = state;
        session.step = None;
        session.sandbox_id = sandbox_id.into();
        session
    }

    struct Fake {
        output: mpsc::UnboundedReceiver<Vec<u8>>,
        writes: Arc<StdMutex<Vec<Vec<u8>>>>,
        sizes: Arc<StdMutex<Vec<TerminalSize>>>,
        code: i32,
    }

    #[async_trait]
    impl Terminal for Fake {
        async fn read(&mut self) -> Result<Option<Vec<u8>>, WbError> {
            Ok(self.output.recv().await)
        }
        async fn write(&mut self, bytes: &[u8]) -> Result<(), WbError> {
            self.writes.lock().unwrap().push(bytes.to_vec());
            Ok(())
        }
        async fn resize(&mut self, size: TerminalSize) -> Result<(), WbError> {
            self.sizes.lock().unwrap().push(size);
            Ok(())
        }
        async fn wait(&mut self) -> Result<i32, WbError> {
            Ok(self.code)
        }
    }

    struct Rig {
        emit: mpsc::UnboundedSender<Vec<u8>>,
        writes: Arc<StdMutex<Vec<Vec<u8>>>>,
        sizes: Arc<StdMutex<Vec<TerminalSize>>>,
    }

    fn rig(code: i32) -> (Rig, Fake) {
        let (emit, output) = mpsc::unbounded_channel();
        let writes = Arc::new(StdMutex::new(Vec::new()));
        let sizes = Arc::new(StdMutex::new(Vec::new()));
        (
            Rig {
                emit,
                writes: writes.clone(),
                sizes: sizes.clone(),
            },
            Fake {
                output,
                writes,
                sizes,
                code,
            },
        )
    }

    fn connected() -> MockConnections {
        let mut connections = MockConnections::new();
        connections
            .expect_token()
            .returning(|_, _| Ok(Some(Token::new("gho_secret"))));
        connections
    }

    fn opening(sandbox: &mut MockSandbox, fakes: Vec<Fake>) {
        let fakes = StdMutex::new(fakes);
        sandbox
            .expect_open_terminal()
            .withf(|id, command, env, size| {
                id == "box-1"
                    && command == "copilot"
                    && env == [("GH_TOKEN".to_owned(), "gho_secret".to_owned())]
                    && *size == TerminalSize::default()
            })
            .times(..)
            .returning(move |_, _, _, _| {
                let fake = fakes.lock().unwrap().remove(0);
                Ok(Box::new(fake))
            });
    }

    async fn next_data(rx: &mut broadcast::Receiver<Output>) -> Vec<u8> {
        match tokio::time::timeout(Duration::from_secs(2), rx.recv()).await {
            Ok(Ok(Output::Data(bytes))) => bytes,
            other => panic!("expected data, got {other:?}"),
        }
    }

    async fn eventually(check: impl Fn() -> bool) {
        for _ in 0..200 {
            if check() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("condition not reached");
    }

    #[tokio::test]
    async fn a_terminal_that_ends_leaves_the_entry_of_a_newer_terminal_in_place() {
        let (rig, fake) = rig(0);
        let live: Live = Arc::default();
        let (older, inbox) = mpsc::channel(COMMANDS);
        let (newer, _newer_inbox) = mpsc::channel::<Command>(COMMANDS);
        live.lock().await.insert("s1".into(), newer.clone());
        drop(rig);
        run("s1".into(), Box::new(fake), inbox, older, Arc::clone(&live)).await;
        let held = live.lock().await;
        assert!(
            held.get("s1")
                .is_some_and(|sender| sender.same_channel(&newer))
        );
    }

    #[tokio::test]
    async fn a_terminal_that_ends_removes_its_own_entry() {
        let (rig, fake) = rig(0);
        let live: Live = Arc::default();
        let (own, inbox) = mpsc::channel(COMMANDS);
        live.lock().await.insert("s1".into(), own.clone());
        drop(rig);
        run("s1".into(), Box::new(fake), inbox, own, Arc::clone(&live)).await;
        assert!(live.lock().await.get("s1").is_none());
    }

    #[tokio::test]
    async fn two_clients_share_one_pty_and_both_see_its_output() {
        let (rig, fake) = rig(0);
        let mut sandbox = MockSandbox::new();
        opening(&mut sandbox, vec![fake]);
        let terminals = Terminals::new(Arc::new(sandbox), Arc::new(connected()));
        let ready = session(State::Ready, "box-1");

        let mut first = terminals.attach(&ready).await.unwrap();
        let mut second = terminals.attach(&ready).await.unwrap();
        rig.emit.send(b"hello".to_vec()).unwrap();

        assert_eq!(next_data(&mut first.output).await, b"hello");
        assert_eq!(next_data(&mut second.output).await, b"hello");
        assert!(first.replay.is_empty());
    }

    #[tokio::test]
    async fn a_new_client_receives_what_was_printed_before_it_came() {
        let (rig, fake) = rig(0);
        let mut sandbox = MockSandbox::new();
        opening(&mut sandbox, vec![fake]);
        let terminals = Terminals::new(Arc::new(sandbox), Arc::new(connected()));
        let ready = session(State::Ready, "box-1");
        let mut first = terminals.attach(&ready).await.unwrap();
        rig.emit.send(b"one ".to_vec()).unwrap();
        rig.emit.send(b"two".to_vec()).unwrap();
        next_data(&mut first.output).await;
        next_data(&mut first.output).await;

        let late = terminals.attach(&ready).await.unwrap();

        assert_eq!(late.replay, b"one two");
    }

    #[tokio::test]
    async fn the_replay_keeps_only_the_last_64_kib() {
        let (rig, fake) = rig(0);
        let mut sandbox = MockSandbox::new();
        opening(&mut sandbox, vec![fake]);
        let terminals = Terminals::new(Arc::new(sandbox), Arc::new(connected()));
        let ready = session(State::Ready, "box-1");
        let mut first = terminals.attach(&ready).await.unwrap();
        let chunk = vec![b'a'; 40 * 1024];
        rig.emit.send(chunk.clone()).unwrap();
        rig.emit.send(chunk).unwrap();
        rig.emit.send(b"END".to_vec()).unwrap();
        for _ in 0..3 {
            next_data(&mut first.output).await;
        }

        let late = terminals.attach(&ready).await.unwrap();

        assert_eq!(late.replay.len(), REPLAY);
        assert!(late.replay.ends_with(b"aaaEND"));
    }

    #[tokio::test]
    async fn input_and_resize_reach_the_pty() {
        let (rig, fake) = rig(0);
        let mut sandbox = MockSandbox::new();
        opening(&mut sandbox, vec![fake]);
        let terminals = Terminals::new(Arc::new(sandbox), Arc::new(connected()));
        let attachment = terminals
            .attach(&session(State::Ready, "box-1"))
            .await
            .unwrap();

        attachment.control.input(b"ls\n".to_vec()).await;
        attachment
            .control
            .resize(TerminalSize {
                cols: 120,
                rows: 40,
            })
            .await;

        eventually(|| {
            rig.writes.lock().unwrap().as_slice() == [b"ls\n".to_vec()]
                && rig.sizes.lock().unwrap().as_slice()
                    == [TerminalSize {
                        cols: 120,
                        rows: 40,
                    }]
        })
        .await;
    }

    #[tokio::test]
    async fn when_the_agent_exits_clients_are_told_and_the_next_attach_starts_it_again() {
        let (rig, fake) = rig(7);
        let (_second_rig, second) = rig_again();
        let mut sandbox = MockSandbox::new();
        opening(&mut sandbox, vec![fake, second]);
        let terminals = Terminals::new(Arc::new(sandbox), Arc::new(connected()));
        let ready = session(State::Ready, "box-1");
        let mut attachment = terminals.attach(&ready).await.unwrap();

        drop(rig.emit);

        let got = tokio::time::timeout(Duration::from_secs(2), attachment.output.recv()).await;
        assert_eq!(got.unwrap().unwrap(), Output::Exit(7));
        let again = terminals.attach(&ready).await.unwrap();
        assert!(again.replay.is_empty());
    }

    fn rig_again() -> (Rig, Fake) {
        rig(0)
    }

    #[tokio::test]
    async fn only_a_ready_session_with_a_sandbox_has_a_terminal() {
        let terminals = Terminals::new(Arc::new(MockSandbox::new()), Arc::new(connected()));
        for session in [
            session(State::Starting, "box-1"),
            session(State::Installing, "box-1"),
            session(State::Failed, "box-1"),
            session(State::Stopped, "box-1"),
            session(State::Ready, ""),
        ] {
            assert!(
                matches!(
                    terminals.attach(&session).await,
                    Err(AttachError::NotAvailable)
                ),
                "{:?}",
                session.state
            );
        }
    }

    #[tokio::test]
    async fn without_a_connection_there_is_no_terminal() {
        let mut connections = MockConnections::new();
        connections.expect_token().returning(|_, _| Ok(None));
        let terminals = Terminals::new(Arc::new(MockSandbox::new()), Arc::new(connections));
        assert!(matches!(
            terminals.attach(&session(State::Ready, "box-1")).await,
            Err(AttachError::NoConnection)
        ));
    }
}
