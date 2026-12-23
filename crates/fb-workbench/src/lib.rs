mod agent;
mod claude;
mod command;
mod error;
mod home;
mod kind;
mod plan;
mod port;
mod reason;
mod state;
mod transcript;

pub use agent::Agent;
#[cfg(feature = "mocks")]
pub use claude::MockClaudeTokens;
pub use claude::{
    CLAUDE_TOKEN_VARIABLE, ClaudeTokens, claude_token, plain, printed_token, sign_in_address,
};
pub use command::{Command, CommandError};
pub use error::Error;
pub use home::{agent_home, sign_in_file};
pub use kind::{Activity, Kind, QUIET};
pub use plan::{APP_FOLDERS, App, Plan, Root};
pub use port::{
    AgentHome, Checked, Checkout, Connections, Exec, Lines, Proposal, Publisher, Sandbox,
    SandboxSpec, Terminal, TerminalSize, Token,
};
#[cfg(feature = "mocks")]
pub use port::{
    MockCheckout, MockConnections, MockLines, MockPublisher, MockSandbox, MockTerminal,
};
pub use reason::{SANDBOX_STOPPED, reason};
pub use state::{Event, Purpose, State, Step, next};
pub use transcript::{Entry, Meter, Quota, Tokens, Transcript, Verdict, Window, headless_command};
