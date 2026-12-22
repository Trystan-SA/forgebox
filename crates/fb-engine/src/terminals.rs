use std::collections::HashMap;
use std::sync::Arc;

use fb_storage::workbench::Session;
use fb_workbench::{
    Activity, Agent, CLAUDE_TOKEN_VARIABLE, ClaudeTokens, Connections, Kind, Sandbox, State,
    Terminal, TerminalSize, sign_in_file,
};
use tokio::sync::{Mutex, broadcast, mpsc, oneshot};
use tokio::time::Instant;
use uuid::Uuid;

use crate::bootlog::BootLog;

pub const REPLAY: usize = 64 * 1024;
const COMMANDS: usize = 64;
const BROADCAST: usize = 256;
const CLOSED: i32 = -1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    Data(Vec<u8>),
    Exit(i32),
}

pub enum Command {
    Attach(oneshot::Sender<Attachment>),
    Status(oneshot::Sender<Activity>),
    Input(Vec<u8>),
    Resize(TerminalSize),
    Close,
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

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Info {
    pub id: String,
    pub kind: Kind,
    pub activity: Activity,
    pub command: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Offered {
    pub kind: Kind,
    pub connected: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum AttachError {
    #[error("terminal not available")]
    NotAvailable,
    #[error("no connection for the agent")]
    NoConnection,
    #[error("terminal: {0}")]
    Backend(#[from] fb_workbench::Error),
    #[error("terminal: {0}")]
    Store(#[from] fb_storage::Error),
}

#[derive(Clone)]
struct Entry {
    id: String,
    kind: Kind,
    command: String,
    commands: mpsc::Sender<Command>,
}

type Live = Arc<Mutex<HashMap<String, Vec<Entry>>>>;

pub struct Terminals {
    sandbox: Arc<dyn Sandbox>,
    connections: Arc<dyn Connections>,
    claude: Option<Arc<dyn ClaudeTokens>>,
    live: Live,
    boot_log: Arc<BootLog>,
    agents: Vec<Agent>,
    signed_in: Arc<Mutex<HashMap<(String, Agent), ()>>>,
}

impl Terminals {
    #[must_use]
    pub fn new(sandbox: Arc<dyn Sandbox>, connections: Arc<dyn Connections>) -> Self {
        Self {
            sandbox,
            connections,
            claude: None,
            live: Live::default(),
            boot_log: Arc::new(BootLog::new()),
            agents: vec![Agent::Copilot],
            signed_in: Arc::default(),
        }
    }

    #[must_use]
    pub fn with_agents(mut self, agents: Vec<Agent>) -> Self {
        self.agents = agents;
        self
    }

    pub async fn offered(&self, session: &Session) -> Result<Vec<Offered>, AttachError> {
        let mut offered = vec![Offered {
            kind: Kind::Shell,
            connected: true,
        }];
        for agent in &self.agents {
            offered.push(Offered {
                kind: Kind::Agent(*agent),
                connected: self.connected(session, *agent).await?,
            });
        }
        Ok(offered)
    }

    async fn token_env(
        &self,
        agent: Agent,
        user: &str,
    ) -> Result<Vec<(String, String)>, AttachError> {
        if agent == Agent::Claude
            && let Some(claude) = &self.claude
        {
            return Ok(claude
                .token(user)
                .await?
                .map(|token| (CLAUDE_TOKEN_VARIABLE.to_owned(), token.expose().to_owned()))
                .into_iter()
                .collect());
        }
        let Some(variable) = agent.token_variable() else {
            return Ok(Vec::new());
        };
        let token = self
            .connections
            .token(agent, user)
            .await?
            .ok_or(AttachError::NoConnection)?;
        Ok(vec![(variable.to_owned(), token.expose().to_owned())])
    }

    async fn connected(&self, session: &Session, agent: Agent) -> Result<bool, AttachError> {
        let key = (session.id.clone(), agent);
        if self.signed_in.lock().await.contains_key(&key) {
            return Ok(true);
        }
        let held = match &self.claude {
            Some(claude) if agent == Agent::Claude => {
                claude.token(&session.created_by).await?.is_some()
            }
            _ => false,
        };
        let connected = match sign_in_file(agent).filter(|_| !held) {
            Some(file) => match self
                .sandbox
                .exec(&session.sandbox_id, &format!("test -s {file}"))
                .await
            {
                Ok(done) => done.success,
                Err(err) => {
                    tracing::warn!(
                        session = %session.id,
                        agent = %agent,
                        error = %err,
                        "terminals: the sign-in of the agent cannot be read, counted as not connected"
                    );
                    false
                }
            },
            None => {
                held || self
                    .connections
                    .token(agent, &session.created_by)
                    .await?
                    .is_some()
            }
        };
        if connected {
            self.signed_in.lock().await.insert(key, ());
        }
        Ok(connected)
    }

    #[must_use]
    pub fn with_claude(mut self, claude: Arc<dyn ClaudeTokens>) -> Self {
        self.claude = Some(claude);
        self
    }

    #[must_use]
    pub fn with_boot_log(mut self, boot_log: Arc<BootLog>) -> Self {
        self.boot_log = boot_log;
        self
    }

    pub async fn open(&self, session: &Session, kind: Kind) -> Result<Info, AttachError> {
        self.launch(session, kind, &kind.command(), "").await
    }

    pub async fn run(
        &self,
        session: &Session,
        command: &fb_workbench::Command,
    ) -> Result<Info, AttachError> {
        self.launch(session, command.kind(), &command.line(), command.name())
            .await
    }

    async fn launch(
        &self,
        session: &Session,
        kind: Kind,
        line: &str,
        command: &str,
    ) -> Result<Info, AttachError> {
        if session.state != State::Ready || session.sandbox_id.is_empty() {
            return Err(AttachError::NotAvailable);
        }
        let env = match kind.agent() {
            Some(agent) => self.token_env(agent, &session.created_by).await?,
            None => Vec::new(),
        };
        let terminal = self
            .sandbox
            .open_terminal(&session.sandbox_id, line, &env, TerminalSize::default())
            .await?;
        let id = Uuid::new_v4().to_string();
        let (commands, inbox) = mpsc::channel(COMMANDS);
        let mut live = self.live.lock().await;
        let first = live.get(&session.id).is_none_or(Vec::is_empty);
        let seed = if first {
            self.boot_log.for_terminal(&session.id)
        } else {
            Vec::new()
        };
        live.entry(session.id.clone()).or_default().push(Entry {
            id: id.clone(),
            kind,
            command: command.to_owned(),
            commands: commands.clone(),
        });
        tokio::spawn(run(
            Running {
                session_id: session.id.clone(),
                terminal_id: id.clone(),
            },
            terminal,
            inbox,
            commands,
            Arc::clone(&self.live),
            seed,
        ));
        Ok(Info {
            id,
            kind,
            activity: Activity::Waiting,
            command: command.to_owned(),
        })
    }

    pub async fn list(&self, session_id: &str) -> Vec<Info> {
        let entries = self
            .live
            .lock()
            .await
            .get(session_id)
            .cloned()
            .unwrap_or_default();
        let mut infos = Vec::with_capacity(entries.len());
        for entry in entries {
            let (reply, answer) = oneshot::channel();
            if entry.commands.send(Command::Status(reply)).await.is_err() {
                continue;
            }
            if let Ok(activity) = answer.await {
                infos.push(Info {
                    id: entry.id,
                    kind: entry.kind,
                    activity,
                    command: entry.command,
                });
            }
        }
        infos
    }

    pub async fn attach(
        &self,
        session: &Session,
        terminal_id: &str,
    ) -> Result<Attachment, AttachError> {
        if session.state != State::Ready || session.sandbox_id.is_empty() {
            return Err(AttachError::NotAvailable);
        }
        let commands = self
            .entry(&session.id, terminal_id)
            .await
            .ok_or(AttachError::NotAvailable)?;
        request(&commands).await.ok_or(AttachError::NotAvailable)
    }

    pub async fn close(&self, session_id: &str, terminal_id: &str) -> bool {
        let Some(commands) = self.entry(session_id, terminal_id).await else {
            return false;
        };
        forget(&self.live, session_id, terminal_id).await;
        if commands.send(Command::Close).await.is_err() {
            tracing::debug!(session = %session_id, terminal = %terminal_id, "terminal: already ended when closed");
        }
        true
    }

    pub async fn close_all(&self, session_id: &str) {
        let entries = self
            .live
            .lock()
            .await
            .remove(session_id)
            .unwrap_or_default();
        self.signed_in
            .lock()
            .await
            .retain(|(session, _), ()| session != session_id);
        for entry in entries {
            if entry.commands.send(Command::Close).await.is_err() {
                tracing::debug!(session = %session_id, terminal = %entry.id, "terminal: already ended when closed");
            }
        }
    }

    async fn entry(&self, session_id: &str, terminal_id: &str) -> Option<mpsc::Sender<Command>> {
        self.live
            .lock()
            .await
            .get(session_id)?
            .iter()
            .find(|entry| entry.id == terminal_id)
            .map(|entry| entry.commands.clone())
    }
}

async fn forget(live: &Live, session_id: &str, terminal_id: &str) {
    let mut held = live.lock().await;
    if let Some(entries) = held.get_mut(session_id) {
        entries.retain(|entry| entry.id != terminal_id);
        if entries.is_empty() {
            held.remove(session_id);
        }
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

struct Running {
    session_id: String,
    terminal_id: String,
}

async fn run(
    running: Running,
    mut terminal: Box<dyn Terminal>,
    mut inbox: mpsc::Receiver<Command>,
    commands: mpsc::Sender<Command>,
    live: Live,
    seed: Vec<u8>,
) {
    let Running {
        session_id,
        terminal_id,
    } = running;
    let (output, _) = broadcast::channel(BROADCAST);
    let mut replay = Vec::new();
    remember(&mut replay, &seed);
    let mut last_output: Option<Instant> = None;
    let mut closed = false;
    loop {
        tokio::select! {
            read = terminal.read() => match read {
                Ok(Some(bytes)) => {
                    last_output = Some(Instant::now());
                    remember(&mut replay, &bytes);
                    if output.send(Output::Data(bytes)).is_err() {
                        tracing::trace!(session = %session_id, terminal = %terminal_id, "terminal: no client attached, output kept for the replay");
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    tracing::warn!(session = %session_id, terminal = %terminal_id, error = %err, "terminal: read failed, closing the terminal");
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
                        tracing::debug!(session = %session_id, terminal = %terminal_id, "terminal: the client gave up attaching");
                    }
                }
                Some(Command::Status(reply)) => {
                    let activity = Activity::of(last_output.map(|at| at.elapsed()));
                    if reply.send(activity).is_err() {
                        tracing::debug!(session = %session_id, terminal = %terminal_id, "terminal: the status was not wanted any more");
                    }
                }
                Some(Command::Input(bytes)) => {
                    if let Err(err) = terminal.write(&bytes).await {
                        tracing::warn!(session = %session_id, terminal = %terminal_id, error = %err, "terminal: write failed");
                    }
                }
                Some(Command::Resize(size)) => {
                    if let Err(err) = terminal.resize(size).await {
                        tracing::warn!(session = %session_id, terminal = %terminal_id, error = %err, "terminal: resize failed");
                    }
                }
                Some(Command::Close) => {
                    closed = true;
                    break;
                }
                None => break,
            },
        }
    }
    drop(inbox);
    let code = if closed {
        drop(terminal);
        CLOSED
    } else {
        match terminal.wait().await {
            Ok(code) => code,
            Err(err) => {
                tracing::warn!(session = %session_id, terminal = %terminal_id, error = %err, "terminal: exit status unknown, reporting -1");
                CLOSED
            }
        }
    };
    forget(&live, &session_id, &terminal_id).await;
    if output.send(Output::Exit(code)).is_err() {
        tracing::debug!(session = %session_id, terminal = %terminal_id, code, "terminal: ended with no client attached");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex as StdMutex;
    use std::time::Duration;

    use async_trait::async_trait;
    use chrono::{DateTime, Utc};
    use fb_workbench::{
        Activity, Agent, Error as WbError, Kind, MockConnections, MockSandbox, Terminal, Token,
    };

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
                    && command == "copilot; exec bash -l"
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

    const AGENT: Kind = Kind::Agent(Agent::Copilot);

    fn terminals_with(fakes: Vec<Fake>) -> Terminals {
        let mut sandbox = MockSandbox::new();
        opening(&mut sandbox, fakes);
        Terminals::new(Arc::new(sandbox), Arc::new(connected()))
    }

    async fn opened(terminals: &Terminals, session: &Session) -> (Info, Attachment) {
        let info = terminals.open(session, AGENT).await.unwrap();
        let attachment = terminals.attach(session, &info.id).await.unwrap();
        (info, attachment)
    }

    #[tokio::test]
    async fn an_opened_terminal_is_listed_with_its_kind() {
        let (_rig, fake) = rig(0);
        let terminals = terminals_with(vec![fake]);
        let ready = session(State::Ready, "box-1");

        let info = terminals.open(&ready, AGENT).await.unwrap();

        assert_eq!(info.kind, AGENT);
        assert_eq!(info.command, "");
        assert_eq!(terminals.list("s1").await, vec![info]);
        assert!(terminals.list("other").await.is_empty());
    }

    #[tokio::test]
    async fn a_shell_opens_without_a_connection_and_without_a_token() {
        let (_rig, fake) = rig(0);
        let fakes = StdMutex::new(vec![fake]);
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_open_terminal()
            .withf(|id, command, env, _| id == "box-1" && command == "bash -l" && env.is_empty())
            .returning(move |_, _, _, _| Ok(Box::new(fakes.lock().unwrap().remove(0))));
        let terminals = Terminals::new(Arc::new(sandbox), Arc::new(MockConnections::new()));

        let info = terminals
            .open(&session(State::Ready, "box-1"), Kind::Shell)
            .await
            .unwrap();

        assert_eq!(info.kind, Kind::Shell);
    }

    #[rstest::rstest]
    #[case("shell", Kind::Shell, &[])]
    #[case("copilot", AGENT, &[("GH_TOKEN", "gho_secret")])]
    #[case("claude", Kind::Agent(Agent::Claude), &[])]
    #[tokio::test]
    async fn a_command_opens_a_terminal_that_begins_with_it(
        #[case] kind: &str,
        #[case] expected: Kind,
        #[case] token: &'static [(&'static str, &'static str)],
    ) {
        let (_rig, fake) = rig(0);
        let fakes = StdMutex::new(vec![fake]);
        let command = fb_workbench::Command::parse("Start", kind, "make dev").unwrap();
        let line = command.line();
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_open_terminal()
            .withf(move |id, ran, env, _| {
                let given: Vec<_> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                id == "box-1" && ran == line && given == token
            })
            .times(1)
            .returning(move |_, _, _, _| Ok(Box::new(fakes.lock().unwrap().remove(0))));
        let terminals = Terminals::new(Arc::new(sandbox), Arc::new(connected()));

        let info = terminals
            .run(&session(State::Ready, "box-1"), &command)
            .await
            .unwrap();

        assert_eq!(info.kind, expected);
        assert_eq!(info.command, "Start");
        assert_eq!(terminals.list("s1").await, vec![info]);
    }

    #[tokio::test]
    async fn an_instruction_without_the_connection_of_its_agent_is_refused() {
        let mut connections = MockConnections::new();
        connections.expect_token().returning(|_, _| Ok(None));
        let mut sandbox = MockSandbox::new();
        sandbox.expect_open_terminal().never();
        let terminals = Terminals::new(Arc::new(sandbox), Arc::new(connections));
        let command = fb_workbench::Command::parse("", "copilot", "Start it").unwrap();

        let ran = terminals
            .run(&session(State::Ready, "box-1"), &command)
            .await;

        assert!(matches!(ran, Err(AttachError::NoConnection)));
    }

    #[tokio::test]
    async fn terminals_of_one_session_are_listed_in_the_order_they_were_opened() {
        let (_a, first) = rig(0);
        let (_b, second) = rig(0);
        let terminals = terminals_with(vec![first, second]);
        let ready = session(State::Ready, "box-1");

        let one = terminals.open(&ready, AGENT).await.unwrap();
        let two = terminals.open(&ready, AGENT).await.unwrap();

        let ids: Vec<_> = terminals
            .list("s1")
            .await
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(ids, vec![one.id, two.id]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_terminal_is_working_while_it_prints_and_waiting_once_it_is_quiet() {
        let (rig, fake) = rig(0);
        let terminals = terminals_with(vec![fake]);
        let ready = session(State::Ready, "box-1");
        let (info, mut attachment) = opened(&terminals, &ready).await;
        assert_eq!(terminals.list("s1").await[0].activity, Activity::Waiting);

        rig.emit.send(b"thinking".to_vec()).unwrap();
        next_data(&mut attachment.output).await;
        assert_eq!(terminals.list("s1").await[0].activity, Activity::Working);

        tokio::time::advance(Duration::from_millis(1900)).await;
        assert_eq!(terminals.list("s1").await[0].activity, Activity::Working);

        tokio::time::advance(Duration::from_millis(200)).await;
        let listed = terminals.list("s1").await;
        assert_eq!(listed[0].id, info.id);
        assert_eq!(listed[0].activity, Activity::Waiting);
    }

    #[tokio::test]
    async fn two_clients_share_one_pty_and_both_see_its_output() {
        let (rig, fake) = rig(0);
        let terminals = terminals_with(vec![fake]);
        let ready = session(State::Ready, "box-1");
        let (info, mut first) = opened(&terminals, &ready).await;
        let mut second = terminals.attach(&ready, &info.id).await.unwrap();
        rig.emit.send(b"hello".to_vec()).unwrap();

        assert_eq!(next_data(&mut first.output).await, b"hello");
        assert_eq!(next_data(&mut second.output).await, b"hello");
        assert!(first.replay.is_empty());
    }

    #[tokio::test]
    async fn only_the_first_terminal_of_a_session_opens_with_the_log_of_the_start() {
        let (_a, first) = rig(0);
        let (_b, second) = rig(0);
        let mut sandbox = MockSandbox::new();
        opening(&mut sandbox, vec![first, second]);
        let boot_log = Arc::new(BootLog::new());
        boot_log.line("s1", "▸ Boot: creating the sandbox", &[]);
        boot_log.line("s1", "✓ Ready", &[]);
        let terminals = Terminals::new(Arc::new(sandbox), Arc::new(connected()))
            .with_boot_log(Arc::clone(&boot_log));
        let ready = session(State::Ready, "box-1");

        let (_, one) = opened(&terminals, &ready).await;
        let (_, two) = opened(&terminals, &ready).await;

        assert_eq!(
            one.replay,
            "▸ Boot: creating the sandbox\r\n✓ Ready\r\n".as_bytes()
        );
        assert!(two.replay.is_empty());
    }

    #[tokio::test]
    async fn a_new_client_receives_what_was_printed_before_it_came() {
        let (rig, fake) = rig(0);
        let terminals = terminals_with(vec![fake]);
        let ready = session(State::Ready, "box-1");
        let (info, mut first) = opened(&terminals, &ready).await;
        rig.emit.send(b"one ".to_vec()).unwrap();
        rig.emit.send(b"two".to_vec()).unwrap();
        next_data(&mut first.output).await;
        next_data(&mut first.output).await;

        let late = terminals.attach(&ready, &info.id).await.unwrap();

        assert_eq!(late.replay, b"one two");
    }

    #[tokio::test]
    async fn the_replay_keeps_only_the_last_64_kib() {
        let (rig, fake) = rig(0);
        let terminals = terminals_with(vec![fake]);
        let ready = session(State::Ready, "box-1");
        let (info, mut first) = opened(&terminals, &ready).await;
        let chunk = vec![b'a'; 40 * 1024];
        rig.emit.send(chunk.clone()).unwrap();
        rig.emit.send(chunk).unwrap();
        rig.emit.send(b"END".to_vec()).unwrap();
        for _ in 0..3 {
            next_data(&mut first.output).await;
        }

        let late = terminals.attach(&ready, &info.id).await.unwrap();

        assert_eq!(late.replay.len(), REPLAY);
        assert!(late.replay.ends_with(b"aaaEND"));
    }

    #[tokio::test]
    async fn input_and_resize_reach_the_pty() {
        let (rig, fake) = rig(0);
        let terminals = terminals_with(vec![fake]);
        let (_, attachment) = opened(&terminals, &session(State::Ready, "box-1")).await;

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
    async fn a_terminal_that_ends_tells_its_clients_and_leaves_the_list() {
        let (rig, fake) = rig(7);
        let terminals = terminals_with(vec![fake]);
        let ready = session(State::Ready, "box-1");
        let (info, mut attachment) = opened(&terminals, &ready).await;

        drop(rig.emit);

        let got = tokio::time::timeout(Duration::from_secs(2), attachment.output.recv()).await;
        assert_eq!(got.unwrap().unwrap(), Output::Exit(7));
        assert!(terminals.list("s1").await.is_empty());
        assert!(matches!(
            terminals.attach(&ready, &info.id).await,
            Err(AttachError::NotAvailable)
        ));
    }

    #[tokio::test]
    async fn a_closed_terminal_leaves_the_list_and_the_others_stay() {
        let (_a, first) = rig(0);
        let (_b, second) = rig(0);
        let terminals = terminals_with(vec![first, second]);
        let ready = session(State::Ready, "box-1");
        let (one, mut attached) = opened(&terminals, &ready).await;
        let two = terminals.open(&ready, AGENT).await.unwrap();

        assert!(terminals.close("s1", &one.id).await);

        let got = tokio::time::timeout(Duration::from_secs(2), attached.output.recv()).await;
        assert_eq!(got.unwrap().unwrap(), Output::Exit(-1));
        assert_eq!(terminals.list("s1").await, vec![two]);
        assert!(!terminals.close("s1", &one.id).await);
    }

    #[tokio::test]
    async fn closing_all_the_terminals_of_a_session_empties_its_list() {
        let (_a, first) = rig(0);
        let (_b, second) = rig(0);
        let terminals = terminals_with(vec![first, second]);
        let ready = session(State::Ready, "box-1");
        terminals.open(&ready, AGENT).await.unwrap();
        terminals.open(&ready, AGENT).await.unwrap();

        terminals.close_all("s1").await;

        assert!(terminals.list("s1").await.is_empty());
    }

    #[tokio::test]
    async fn a_terminal_of_another_session_cannot_be_attached() {
        let (_rig, fake) = rig(0);
        let terminals = terminals_with(vec![fake]);
        let info = terminals
            .open(&session(State::Ready, "box-1"), AGENT)
            .await
            .unwrap();
        let mut other = session(State::Ready, "box-2");
        other.id = "s2".into();

        assert!(matches!(
            terminals.attach(&other, &info.id).await,
            Err(AttachError::NotAvailable)
        ));
        assert!(!terminals.close("s2", &info.id).await);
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
                    terminals.open(&session, AGENT).await,
                    Err(AttachError::NotAvailable)
                ),
                "{:?}",
                session.state
            );
            assert!(
                matches!(
                    terminals.attach(&session, "t").await,
                    Err(AttachError::NotAvailable)
                ),
                "{:?}",
                session.state
            );
        }
    }

    fn claude_session() -> Session {
        session(State::Ready, "box-1")
    }

    #[tokio::test]
    async fn claude_opens_without_a_token_and_signs_in_by_itself() {
        let (_rig, fake) = rig(0);
        let fakes = StdMutex::new(vec![fake]);
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_open_terminal()
            .withf(|id, command, env, _| {
                id == "box-1" && command == "claude; exec bash -l" && env.is_empty()
            })
            .returning(move |_, _, _, _| Ok(Box::new(fakes.lock().unwrap().remove(0))));
        let terminals = Terminals::new(Arc::new(sandbox), Arc::new(MockConnections::new()));

        let info = terminals
            .open(&claude_session(), Kind::Agent(Agent::Claude))
            .await
            .unwrap();

        assert_eq!(info.kind, Kind::Agent(Agent::Claude));
    }

    fn exec_of(success: bool) -> fb_workbench::Exec {
        fb_workbench::Exec {
            success,
            output: String::new(),
        }
    }

    #[tokio::test]
    async fn the_kinds_offered_say_which_agent_is_connected() {
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_exec()
            .withf(|id, command| {
                id == "box-1" && command == "test -s /home/forge/.claude/.credentials.json"
            })
            .returning(|_, _| Ok(exec_of(false)));
        let terminals = Terminals::new(Arc::new(sandbox), Arc::new(connected()))
            .with_agents(vec![Agent::Copilot, Agent::Claude]);

        let offered = terminals.offered(&claude_session()).await.unwrap();

        assert_eq!(
            offered,
            vec![
                Offered {
                    kind: Kind::Shell,
                    connected: true
                },
                Offered {
                    kind: Kind::Agent(Agent::Copilot),
                    connected: true
                },
                Offered {
                    kind: Kind::Agent(Agent::Claude),
                    connected: false
                },
            ]
        );
    }

    #[tokio::test]
    async fn closing_a_session_forgets_its_sign_ins() {
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_exec()
            .times(2)
            .returning(|_, _| Ok(exec_of(true)));
        let terminals = Terminals::new(Arc::new(sandbox), Arc::new(MockConnections::new()))
            .with_agents(vec![Agent::Claude]);
        let ready = claude_session();

        terminals.offered(&ready).await.unwrap();
        terminals.offered(&ready).await.unwrap();
        terminals.close_all(&ready.id).await;
        terminals.offered(&ready).await.unwrap();
    }

    #[tokio::test]
    async fn copilot_is_not_connected_without_a_github_connection() {
        let mut connections = MockConnections::new();
        connections.expect_token().returning(|_, _| Ok(None));
        let terminals = Terminals::new(Arc::new(MockSandbox::new()), Arc::new(connections));

        let offered = terminals.offered(&claude_session()).await.unwrap();

        assert_eq!(offered[1].kind, Kind::Agent(Agent::Copilot));
        assert!(!offered[1].connected);
    }

    #[tokio::test]
    async fn a_sign_in_found_once_is_not_looked_for_again_and_a_missing_one_is() {
        let mut sandbox = MockSandbox::new();
        let mut answers = vec![false, true].into_iter();
        sandbox
            .expect_exec()
            .times(2)
            .returning(move |_, _| Ok(exec_of(answers.next().unwrap())));
        let terminals = Terminals::new(Arc::new(sandbox), Arc::new(MockConnections::new()))
            .with_agents(vec![Agent::Claude]);
        let ready = claude_session();

        let states: Vec<bool> = {
            let mut states = Vec::new();
            for _ in 0..4 {
                states.push(terminals.offered(&ready).await.unwrap()[1].connected);
            }
            states
        };

        assert_eq!(states, [false, true, true, true]);
    }

    #[tokio::test]
    async fn a_sign_in_that_cannot_be_read_is_not_connected_and_does_not_fail_the_list() {
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_exec()
            .returning(|_, _| Err(WbError::Backend("docker is down".into())));
        let terminals = Terminals::new(Arc::new(sandbox), Arc::new(MockConnections::new()))
            .with_agents(vec![Agent::Claude]);

        let offered = terminals.offered(&claude_session()).await.unwrap();

        assert_eq!(offered[0].kind, Kind::Shell);
        assert_eq!(offered[1].kind, Kind::Agent(Agent::Claude));
        assert!(!offered[1].connected);
    }

    #[tokio::test]
    async fn an_agent_without_a_connection_has_no_terminal() {
        let mut connections = MockConnections::new();
        connections.expect_token().returning(|_, _| Ok(None));
        let terminals = Terminals::new(Arc::new(MockSandbox::new()), Arc::new(connections));
        assert!(matches!(
            terminals.open(&session(State::Ready, "box-1"), AGENT).await,
            Err(AttachError::NoConnection)
        ));
    }

    #[rstest::rstest]
    #[case::held(Some("sk-ant-oat01-a"), 1)]
    #[case::not_held(None, 0)]
    #[tokio::test]
    async fn a_claude_terminal_gets_the_token_of_its_person_when_there_is_one(
        #[case] held: Option<&'static str>,
        #[case] variables: usize,
    ) {
        let mut claude = fb_workbench::MockClaudeTokens::new();
        claude
            .expect_token()
            .returning(move |_| Ok(held.map(fb_workbench::Token::new)));
        let terminals = Terminals::new(
            Arc::new(MockSandbox::new()),
            Arc::new(MockConnections::new()),
        )
        .with_claude(Arc::new(claude));

        let env = terminals.token_env(Agent::Claude, "ana").await.unwrap();

        assert_eq!(env.len(), variables);
        assert!(env.iter().all(|(name, _)| name == CLAUDE_TOKEN_VARIABLE));
    }
}
