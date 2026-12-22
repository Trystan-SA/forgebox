use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use fb_workbench::{
    Agent, ClaudeTokens, Error, Sandbox, SandboxSpec, Terminal, TerminalSize, Token, claude_token,
    plain, printed_token, sign_in_address,
};
use tokio::sync::Mutex;

const COMMAND: &str = "stty cols 1000; claude setup-token";
const SIZE: TerminalSize = TerminalSize {
    cols: TerminalSize::MAX,
    rows: 50,
};
const ADDRESS_WITHIN: Duration = Duration::from_secs(30);
const TOKEN_WITHIN: Duration = Duration::from_secs(60);
const ATTEMPT_LASTS: Duration = Duration::from_secs(600);
const TYPING_PAUSE: Duration = Duration::from_millis(300);
const REFUSALS: [&str; 2] = ["OAuth error", "look like the full code"];
const MARKED: char = '✘';
const SHOWN: usize = 300;

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("no sign-in is waiting for a code: start again")]
    NoAttempt,
    #[error("that is not a Claude token: it starts with sk-ant-oat01-")]
    NotAToken,
    #[error("enter the code")]
    NoCode,
    #[error("claude setup-token failed: {0}")]
    Program(String),
    #[error(transparent)]
    Workbench(#[from] Error),
}

struct Attempt {
    sandbox: String,
    terminal: Box<dyn Terminal>,
}

pub struct ClaudeConnect {
    sandbox: Arc<dyn Sandbox>,
    tokens: Arc<dyn ClaudeTokens>,
    image: String,
    attempts: Arc<Mutex<HashMap<String, Attempt>>>,
}

impl ClaudeConnect {
    #[must_use]
    pub fn new(sandbox: Arc<dyn Sandbox>, tokens: Arc<dyn ClaudeTokens>, image: String) -> Self {
        Self {
            sandbox,
            tokens,
            image,
            attempts: Arc::default(),
        }
    }

    pub async fn connected(&self, user_id: &str) -> Result<bool, Error> {
        Ok(self.tokens.token(user_id).await?.is_some())
    }

    pub async fn paste(&self, user_id: &str, pasted: &str) -> Result<(), ConnectError> {
        let token = claude_token(pasted).ok_or(ConnectError::NotAToken)?;
        Ok(self.tokens.save(user_id, &token).await?)
    }

    pub async fn disconnect(&self, user_id: &str) -> Result<(), Error> {
        self.tokens.forget(user_id).await
    }

    pub async fn start(&self, user_id: &str) -> Result<String, ConnectError> {
        if let Some(previous) = self.attempts.lock().await.remove(user_id) {
            discard(&*self.sandbox, &previous.sandbox).await;
        }
        let spec = SandboxSpec {
            image: self.image.clone(),
            domains: Agent::Claude
                .domains()
                .iter()
                .map(|domain| (*domain).to_owned())
                .collect(),
            agent_homes: Vec::new(),
        };
        let sandbox = self.sandbox.create(&spec).await?;
        match self.address(&sandbox).await {
            Ok((terminal, address)) => {
                let attempt = Attempt {
                    sandbox: sandbox.clone(),
                    terminal,
                };
                let replaced = self
                    .attempts
                    .lock()
                    .await
                    .insert(user_id.to_owned(), attempt);
                if let Some(replaced) = replaced {
                    discard(&*self.sandbox, &replaced.sandbox).await;
                }
                self.expire(user_id.to_owned(), sandbox);
                Ok(address)
            }
            Err(err) => {
                discard(&*self.sandbox, &sandbox).await;
                Err(err)
            }
        }
    }

    pub async fn finish(&self, user_id: &str, code: &str) -> Result<(), ConnectError> {
        let code = code.trim();
        if code.is_empty() || code.chars().any(char::is_control) {
            return Err(ConnectError::NoCode);
        }
        let mut attempt = self
            .attempts
            .lock()
            .await
            .remove(user_id)
            .ok_or(ConnectError::NoAttempt)?;
        let token = exchange(&mut *attempt.terminal, code).await;
        discard(&*self.sandbox, &attempt.sandbox).await;
        Ok(self.tokens.save(user_id, &token?).await?)
    }

    async fn address(&self, sandbox: &str) -> Result<(Box<dyn Terminal>, String), ConnectError> {
        let mut terminal = self
            .sandbox
            .open_terminal(sandbox, COMMAND, &[], SIZE)
            .await?;
        let address = read_until(&mut *terminal, ADDRESS_WITHIN, |output| {
            sign_in_address(output).map(Ok)
        })
        .await?;
        Ok((terminal, address))
    }

    fn expire(&self, user_id: String, sandbox: String) {
        let attempts = Arc::clone(&self.attempts);
        let sandboxes = Arc::clone(&self.sandbox);
        tokio::spawn(async move {
            tokio::time::sleep(ATTEMPT_LASTS).await;
            let mut attempts = attempts.lock().await;
            if attempts.get(&user_id).is_some_and(|a| a.sandbox == sandbox) {
                attempts.remove(&user_id);
                drop(attempts);
                discard(&*sandboxes, &sandbox).await;
            }
        });
    }
}

async fn discard(sandbox: &dyn Sandbox, id: &str) {
    if let Err(err) = sandbox.destroy(id).await {
        tracing::error!(container = %id, error = %err, "removing a Claude sign-in sandbox failed");
    }
}

async fn exchange(terminal: &mut dyn Terminal, code: &str) -> Result<Token, ConnectError> {
    terminal.write(code.as_bytes()).await?;
    tokio::time::sleep(TYPING_PAUSE).await;
    terminal.write(b"\r").await?;
    read_until(terminal, TOKEN_WITHIN, |output| {
        if let Some(token) = printed_token(output) {
            return Some(Ok(token));
        }
        refusal(output).map(Err)
    })
    .await
}

async fn read_until<T>(
    terminal: &mut dyn Terminal,
    within: Duration,
    found: impl Fn(&str) -> Option<Result<T, String>>,
) -> Result<T, ConnectError> {
    let deadline = tokio::time::Instant::now() + within;
    let mut bytes = Vec::new();
    loop {
        let output = String::from_utf8_lossy(&bytes).into_owned();
        if let Some(outcome) = found(&output) {
            return outcome.map_err(ConnectError::Program);
        }
        match tokio::time::timeout_at(deadline, terminal.read()).await {
            Ok(Ok(Some(chunk))) => bytes.extend(chunk),
            Ok(Ok(None)) => return Err(ConnectError::Program(said(&output))),
            Ok(Err(err)) => return Err(err.into()),
            Err(_) => {
                return Err(ConnectError::Program(format!(
                    "no answer after {} seconds: {}",
                    within.as_secs(),
                    said(&output)
                )));
            }
        }
    }
}

fn refusal(output: &str) -> Option<String> {
    let text = said(output);
    let at = REFUSALS.iter().find_map(|words| text.find(words))?;
    let from = text[..at]
        .rfind(MARKED)
        .map_or(at, |mark| mark + MARKED.len_utf8());
    Some(text[from..].trim().to_owned())
}

fn said(output: &str) -> String {
    let words: Vec<String> = plain(output)
        .split_whitespace()
        .map(|word| {
            if word.contains("sk-ant-") {
                "[token]".into()
            } else {
                word.to_owned()
            }
        })
        .collect();
    let text = words.join(" ");
    let from = text.floor_char_boundary(text.len().saturating_sub(SHOWN));
    text[from..].to_owned()
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use fb_workbench::{MockClaudeTokens, MockSandbox, MockTerminal};

    use super::*;

    const LINK: &str = "\x1b]8;id=1;https://claude.ai/oauth/authorize?x=1\x07link\x1b]8;;\x07";

    fn terminal(chunks: &[&str]) -> MockTerminal {
        let mut chunks: VecDeque<Vec<u8>> = chunks.iter().map(|c| c.as_bytes().to_vec()).collect();
        let mut terminal = MockTerminal::new();
        terminal
            .expect_read()
            .returning(move || Ok(chunks.pop_front()));
        terminal.expect_write().returning(|_| Ok(()));
        terminal
    }

    fn connect(chunks: &'static [&'static str], tokens: MockClaudeTokens) -> ClaudeConnect {
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_create()
            .withf(|spec| {
                spec.agent_homes.is_empty()
                    && spec.domains.contains(&"api.anthropic.com".to_owned())
            })
            .returning(|_| Ok("box".into()));
        sandbox
            .expect_open_terminal()
            .returning(move |_, _, _, _| Ok(Box::new(terminal(chunks))));
        sandbox.expect_destroy().times(1).returning(|_| Ok(()));
        ClaudeConnect::new(Arc::new(sandbox), Arc::new(tokens), "img".into())
    }

    #[tokio::test(start_paused = true)]
    async fn the_code_is_exchanged_for_a_token_which_is_kept() {
        let mut tokens = MockClaudeTokens::new();
        tokens
            .expect_save()
            .withf(|user, token| user == "ana" && token.expose() == "sk-ant-oat01-abc")
            .times(1)
            .returning(|_, _| Ok(()));
        let connect = connect(&[LINK, "Token: sk-ant-oat01-abc\r\n"], tokens);

        let address = connect.start("ana").await.unwrap();
        assert_eq!(address, "https://claude.ai/oauth/authorize?x=1");
        connect.finish("ana", " code#state ").await.unwrap();
        assert!(matches!(
            connect.finish("ana", "again").await,
            Err(ConnectError::NoAttempt)
        ));
    }

    #[rstest::rstest]
    #[case(
        &[LINK, "\r\nOAuth error: invalid code\r\n"],
        "claude setup-token failed: OAuth error: invalid code"
    )]
    #[case(
        &[LINK, "***de \u{2718}\x1b[3GThat doesn't\x1b[16Glook like the full code."],
        "claude setup-token failed: That doesn't look like the full code."
    )]
    #[tokio::test(start_paused = true)]
    async fn a_refused_code_says_what_the_program_said_and_keeps_nothing(
        #[case] chunks: &'static [&'static str],
        #[case] message: &str,
    ) {
        let connect = connect(chunks, MockClaudeTokens::new());
        connect.start("ana").await.unwrap();
        let err = connect.finish("ana", "bad").await.unwrap_err();
        assert_eq!(err.to_string(), message);
    }

    #[tokio::test(start_paused = true)]
    async fn a_program_that_ends_without_an_address_fails_and_leaves_no_sandbox() {
        let connect = connect(&["claude: not found"], MockClaudeTokens::new());
        let err = connect.start("ana").await.unwrap_err();
        assert!(err.to_string().contains("claude: not found"), "{err}");
    }

    #[tokio::test(start_paused = true)]
    async fn an_attempt_nobody_finishes_is_removed() {
        let connect = connect(&[LINK], MockClaudeTokens::new());
        connect.start("ana").await.unwrap();
        tokio::time::sleep(ATTEMPT_LASTS + Duration::from_secs(1)).await;
        assert!(matches!(
            connect.finish("ana", "late").await,
            Err(ConnectError::NoAttempt)
        ));
    }

    #[rstest::rstest]
    #[case("", true)]
    #[case("a\rb", true)]
    #[case("abc", false)]
    #[tokio::test]
    async fn a_code_is_one_line(#[case] code: &str, #[case] refused: bool) {
        let connect = ClaudeConnect::new(
            Arc::new(MockSandbox::new()),
            Arc::new(MockClaudeTokens::new()),
            "img".into(),
        );
        let err = connect.finish("ana", code).await.unwrap_err();
        assert_eq!(matches!(err, ConnectError::NoCode), refused);
    }

    #[tokio::test]
    async fn only_a_claude_token_can_be_pasted() {
        let connect = ClaudeConnect::new(
            Arc::new(MockSandbox::new()),
            Arc::new(MockClaudeTokens::new()),
            "img".into(),
        );
        assert!(matches!(
            connect.paste("ana", "hello").await,
            Err(ConnectError::NotAToken)
        ));
    }
}
