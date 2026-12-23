use std::fmt;
use std::net::SocketAddr;
use std::path::Path;

use async_trait::async_trait;
use tempfile::TempDir;

use crate::agent::Agent;
use crate::error::Error;
use crate::plan::Root;

#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl Token {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(***)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxSpec {
    pub image: String,
    pub domains: Vec<String>,
    pub agent_homes: Vec<AgentHome>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentHome {
    pub volume: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exec {
    pub success: bool,
    pub output: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalSize {
    pub cols: u16,
    pub rows: u16,
}

impl TerminalSize {
    pub const MAX: u16 = 1000;

    #[must_use]
    pub fn parse(cols: u64, rows: u64) -> Option<Self> {
        let valid = |n: u64| (1..=u64::from(Self::MAX)).contains(&n);
        if !valid(cols) || !valid(rows) {
            return None;
        }
        Some(Self {
            cols: u16::try_from(cols).ok()?,
            rows: u16::try_from(rows).ok()?,
        })
    }
}

impl Default for TerminalSize {
    fn default() -> Self {
        Self { cols: 80, rows: 24 }
    }
}

pub struct Checked {
    dir: TempDir,
    pub root: Root,
    pub log: String,
}

impl Checked {
    #[must_use]
    pub fn new(dir: TempDir, root: Root) -> Self {
        Self {
            dir,
            root,
            log: String::new(),
        }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        self.dir.path()
    }
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait Terminal: Send {
    async fn read(&mut self) -> Result<Option<Vec<u8>>, Error>;
    async fn write(&mut self, bytes: &[u8]) -> Result<(), Error>;
    async fn resize(&mut self, size: TerminalSize) -> Result<(), Error>;
    async fn wait(&mut self) -> Result<i32, Error>;
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait Lines: Send {
    async fn next_line(&mut self) -> Result<Option<String>, Error>;
    async fn finish(&mut self) -> Result<Exec, Error>;
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait Sandbox: Send + Sync {
    async fn create(&self, spec: &SandboxSpec) -> Result<String, Error>;
    async fn allow(&self, id: &str, domains: &[String]) -> Result<(), Error>;
    async fn copy_in(&self, id: &str, from: &Path) -> Result<(), Error>;
    async fn exec(&self, id: &str, command: &str) -> Result<Exec, Error>;
    async fn spawn(&self, id: &str, command: &str) -> Result<(), Error>;
    async fn stream(
        &self,
        id: &str,
        command: &str,
        input: &str,
        env: &[(String, String)],
    ) -> Result<Box<dyn Lines>, Error>;
    async fn port_open(&self, id: &str, port: u16) -> Result<bool, Error>;
    async fn address(&self, id: &str, port: u16) -> Result<SocketAddr, Error>;
    async fn open_terminal(
        &self,
        id: &str,
        command: &str,
        env: &[(String, String)],
        size: TerminalSize,
    ) -> Result<Box<dyn Terminal>, Error>;
    async fn running(&self, id: &str) -> Result<bool, Error>;
    async fn pause(&self, id: &str) -> Result<(), Error>;
    async fn resume(&self, id: &str) -> Result<(), Error>;
    async fn destroy(&self, id: &str) -> Result<(), Error>;
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait Checkout: Send + Sync {
    async fn checkout(&self, repository: &str, token: &Token) -> Result<Checked, Error>;
    async fn apply(&self, checked: Checked, changes: &str) -> Result<Checked, Error>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub repository: String,
    pub branch: String,
    pub title: String,
    pub body: String,
    pub changes: String,
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait Publisher: Send + Sync {
    async fn publish(&self, proposal: &Proposal, token: &Token) -> Result<String, Error>;
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait Connections: Send + Sync {
    async fn token(&self, agent: Agent, user_id: &str) -> Result<Option<Token>, Error>;
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[test]
    fn a_token_never_shows_in_debug_output() {
        let token = Token::new("gho_secret");
        assert_eq!(format!("{token:?}"), "Token(***)");
        assert_eq!(format!("{:?}", Some(&token)), "Some(Token(***))");
        assert_eq!(token.expose(), "gho_secret");
    }

    #[rstest]
    #[case(80, 24, Some((80, 24)))]
    #[case(1, 1, Some((1, 1)))]
    #[case(1000, 1000, Some((1000, 1000)))]
    #[case(0, 24, None)]
    #[case(80, 0, None)]
    #[case(1001, 24, None)]
    #[case(80, 1001, None)]
    #[case(70_000, 24, None)]
    fn a_window_size_is_from_1_to_1000(
        #[case] cols: u64,
        #[case] rows: u64,
        #[case] expected: Option<(u16, u16)>,
    ) {
        let got = TerminalSize::parse(cols, rows).map(|size| (size.cols, size.rows));
        assert_eq!(got, expected);
    }
}
