use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use async_trait::async_trait;
use fb_crypto::SecretBox;
use fb_engine::claude::ClaudeConnect;
use fb_engine::doctor::Doctor;
use fb_engine::factory::{self, Executor};
use fb_engine::terminals::Terminals;
use fb_engine::workbench::{Records, Service, Settings, Workbench};
use fb_plugins::Registry;
use fb_storage::{ClaudeTokenStore, GitHubConnectionStore, PgStore};
use fb_vm::{Container, GitCheckout};
use fb_workbench::{Agent, ClaudeTokens, Connections, Error, Sandbox, Token};
use tokio_util::sync::CancellationToken;

use crate::publish::GitHubPublisher;

const RECONCILE_EVERY: Duration = Duration::from_secs(30);

pub struct GitHubConnections {
    store: Arc<dyn GitHubConnectionStore>,
    secret: Arc<SecretBox>,
}

impl GitHubConnections {
    #[must_use]
    pub fn new(store: Arc<dyn GitHubConnectionStore>, secret: Arc<SecretBox>) -> Self {
        Self { store, secret }
    }
}

#[async_trait]
impl Connections for GitHubConnections {
    async fn token(&self, _agent: Agent, _user_id: &str) -> Result<Option<Token>, Error> {
        let connections = self
            .store
            .list_github_connections()
            .await
            .map_err(|err| Error::Backend(format!("list the GitHub connections: {err}")))?;
        let Some(latest) = connections.into_iter().max_by_key(|c| c.created_at) else {
            return Ok(None);
        };
        let plain = self.secret.decrypt(&latest.token_sealed).map_err(|err| {
            Error::Backend(format!(
                "the GitHub token of connection {} cannot be opened: {err}",
                latest.login
            ))
        })?;
        String::from_utf8(plain)
            .map(|token| Some(Token::new(token)))
            .map_err(|err| {
                Error::Backend(format!(
                    "the GitHub token of connection {} is not text: {}",
                    latest.login,
                    err.utf8_error()
                ))
            })
    }
}

pub struct SealedClaudeTokens {
    store: Arc<dyn ClaudeTokenStore>,
    secret: Arc<SecretBox>,
}

#[async_trait]
impl ClaudeTokens for SealedClaudeTokens {
    async fn token(&self, user_id: &str) -> Result<Option<Token>, Error> {
        let Some(sealed) = self
            .store
            .claude_token(user_id)
            .await
            .map_err(|err| Error::Backend(format!("read the Claude token: {err}")))?
        else {
            return Ok(None);
        };
        let plain = self
            .secret
            .decrypt(&sealed)
            .map_err(|err| Error::Backend(format!("the Claude token cannot be opened: {err}")))?;
        String::from_utf8(plain)
            .map(|token| Some(Token::new(token)))
            .map_err(|err| {
                Error::Backend(format!(
                    "the Claude token is not text: {}",
                    err.utf8_error()
                ))
            })
    }

    async fn save(&self, user_id: &str, token: &Token) -> Result<(), Error> {
        let sealed = self
            .secret
            .encrypt(token.expose().as_bytes())
            .map_err(|err| Error::Backend(format!("seal the Claude token: {err}")))?;
        self.store
            .save_claude_token(user_id, &sealed)
            .await
            .map_err(|err| Error::Backend(format!("keep the Claude token: {err}")))
    }

    async fn forget(&self, user_id: &str) -> Result<(), Error> {
        self.store
            .delete_claude_token(user_id)
            .await
            .map(drop)
            .map_err(|err| Error::Backend(format!("remove the Claude token: {err}")))
    }
}

pub fn enabled(role: crate::cli::Role, config: &fb_config::Workbench) -> bool {
    role.runs_worker() && config.backend == fb_config::WorkbenchBackend::Container
}

pub fn service(
    store: &Arc<PgStore>,
    secret: Arc<SecretBox>,
    config: &fb_config::Workbench,
) -> anyhow::Result<Arc<Service>> {
    let agents = agents_of(&config.agents)?;
    let sandbox: Arc<dyn Sandbox> = Arc::new(Container::default());
    let claude: Arc<dyn ClaudeTokens> = Arc::new(SealedClaudeTokens {
        store: store.clone(),
        secret: secret.clone(),
    });
    let connections: Arc<dyn Connections> = Arc::new(GitHubConnections::new(store.clone(), secret));
    let connect = ClaudeConnect::new(sandbox.clone(), claude.clone(), config.image.clone());
    let workbench = Arc::new(Workbench::new(
        store.clone(),
        Records {
            units: store.clone(),
            projects: store.clone(),
            skills: store.clone(),
            runs: store.clone(),
        },
        sandbox.clone(),
        Arc::new(GitCheckout::default()),
        connections.clone(),
        Settings {
            image: config.image.clone(),
            agents: agents.clone(),
            allowed_domains: config.allowed_domains.clone(),
            timeouts: None,
        },
    ));
    let boot_log = workbench.log();
    Ok(Arc::new(Service {
        workbench,
        claude: connect,
        terminals: Terminals::new(sandbox.clone(), connections)
            .with_claude(claude)
            .with_boot_log(boot_log)
            .with_agents(agents),
        store: store.clone(),
        sandbox,
    }))
}

fn agents_of(names: &[String]) -> anyhow::Result<Vec<Agent>> {
    let mut agents = Vec::new();
    for name in names {
        let agent: Agent = name
            .parse()
            .with_context(|| format!("workbench.agents: {name:?}"))?;
        if !agents.contains(&agent) {
            agents.push(agent);
        }
    }
    Ok(agents)
}

const RUNS_AT_ONCE: usize = 2;
const IDLE: Duration = Duration::from_secs(2);
const RECOVER_EVERY: Duration = Duration::from_secs(15);

pub fn executor(
    store: &Arc<PgStore>,
    secret: Arc<SecretBox>,
    config: &fb_config::Workbench,
) -> Arc<Executor> {
    Arc::new(Executor {
        runs: store.clone(),
        journal: store.clone(),
        units: store.clone(),
        factories: store.clone(),
        projects: store.clone(),
        sandbox: Arc::new(Container::default()),
        checkout: Arc::new(GitCheckout::default()),
        publisher: Arc::new(GitHubPublisher::default()),
        connections: Arc::new(GitHubConnections::new(store.clone(), secret.clone())),
        claude: Arc::new(SealedClaudeTokens {
            store: store.clone(),
            secret,
        }),
        settings: factory::Settings {
            image: config.image.clone(),
            allowed_domains: config.allowed_domains.clone(),
            run_limit: Duration::from_secs(30 * 60),
            report_every: Duration::from_secs(5),
            lost_after: Duration::from_secs(60),
        },
    })
}

pub async fn run_lines(executor: Arc<Executor>, shutdown: CancellationToken) {
    let mut loops = tokio::task::JoinSet::new();
    for _ in 0..RUNS_AT_ONCE {
        loops.spawn(run_loop(executor.clone(), shutdown.clone()));
    }
    loops.spawn(recover_loop(executor, shutdown));
    while let Some(joined) = loops.join_next().await {
        if let Err(err) = joined {
            tracing::error!(error = %err, "factory: a loop ended");
        }
    }
}

async fn run_loop(executor: Arc<Executor>, shutdown: CancellationToken) {
    loop {
        if shutdown.is_cancelled() {
            return;
        }
        match executor.run_next(&shutdown).await {
            Ok(true) => continue,
            Ok(false) => {}
            Err(err) => tracing::error!(error = %err, "factory: store failed"),
        }
        tokio::select! {
            () = shutdown.cancelled() => return,
            () = tokio::time::sleep(IDLE) => {}
        }
    }
}

async fn recover_loop(executor: Arc<Executor>, shutdown: CancellationToken) {
    let mut tick = tokio::time::interval(RECOVER_EVERY);
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            _ = tick.tick() => {
                if let Err(err) = executor.recover().await {
                    tracing::warn!(error = %err, "factory: lost runs not recovered");
                }
            }
        }
    }
}

const DIAGNOSIS_LIMIT: Duration = Duration::from_secs(10 * 60);
const DIAGNOSIS_LOST_AFTER: Duration = Duration::from_secs(15 * 60);
const DIAGNOSES_RECOVERED_EVERY: Duration = Duration::from_secs(60);

pub fn doctor(
    store: &Arc<PgStore>,
    secret: Arc<SecretBox>,
    config: &fb_config::Workbench,
    providers: Arc<Registry>,
    with_sandbox: bool,
) -> Arc<Doctor> {
    Arc::new(Doctor {
        diagnoses: store.clone(),
        units: store.clone(),
        factories: store.clone(),
        runs: store.clone(),
        journal: store.clone(),
        providers,
        sandbox: with_sandbox.then(|| Arc::new(Container::default()) as Arc<dyn Sandbox>),
        claude: Arc::new(SealedClaudeTokens {
            store: store.clone(),
            secret,
        }),
        image: config.image.clone(),
        limit: DIAGNOSIS_LIMIT,
        lost_after: DIAGNOSIS_LOST_AFTER,
    })
}

pub async fn run_doctor(doctor: Arc<Doctor>, shutdown: CancellationToken) {
    let examining = async {
        loop {
            if shutdown.is_cancelled() {
                return;
            }
            match doctor.run_next(&shutdown).await {
                Ok(true) => continue,
                Ok(false) => {}
                Err(err) => tracing::error!(error = %err, "doctor: store failed"),
            }
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = tokio::time::sleep(IDLE) => {}
            }
        }
    };
    let recovering = async {
        let mut tick = tokio::time::interval(DIAGNOSES_RECOVERED_EVERY);
        loop {
            tokio::select! {
                () = shutdown.cancelled() => return,
                _ = tick.tick() => {
                    if let Err(err) = doctor.recover().await {
                        tracing::warn!(error = %err, "doctor: lost diagnoses not recovered");
                    }
                }
            }
        }
    };
    tokio::join!(examining, recovering);
}

pub async fn reconcile_loop(service: Arc<Service>, shutdown: CancellationToken) {
    let mut tick = tokio::time::interval(RECONCILE_EVERY);
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            _ = tick.tick() => {
                if let Err(err) = service.workbench.reconcile().await {
                    tracing::warn!(error = %err, "workbench: reconcile failed");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use fb_storage::{GitHubConnection, MockGitHubConnectionStore};

    use super::*;

    #[rstest::rstest]
    #[case(&[], &[])]
    #[case(&["copilot"], &[Agent::Copilot])]
    #[case(&["claude", "copilot", "claude"], &[Agent::Claude, Agent::Copilot])]
    fn the_declared_agents_are_read_once_each_in_order(
        #[case] names: &[&str],
        #[case] expected: &[Agent],
    ) {
        let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
        assert_eq!(agents_of(&names).unwrap(), expected);
    }

    #[test]
    fn an_agent_nobody_built_stops_the_start_and_is_named() {
        let err = agents_of(&["copilot".into(), "codex".into()]).unwrap_err();
        assert_eq!(
            format!("{err:#}"),
            "workbench.agents: \"codex\": unknown agent \"codex\""
        );
    }

    #[rstest::rstest]
    #[case(crate::cli::Role::All, fb_config::WorkbenchBackend::Container, true)]
    #[case(crate::cli::Role::Worker, fb_config::WorkbenchBackend::Container, true)]
    #[case(
        crate::cli::Role::Gateway,
        fb_config::WorkbenchBackend::Container,
        false
    )]
    #[case(crate::cli::Role::All, fb_config::WorkbenchBackend::None, false)]
    #[case(crate::cli::Role::Worker, fb_config::WorkbenchBackend::None, false)]
    fn the_workbench_runs_only_on_a_worker_with_a_chosen_backend(
        #[case] role: crate::cli::Role,
        #[case] backend: fb_config::WorkbenchBackend,
        #[case] expected: bool,
    ) {
        let config = fb_config::Workbench {
            backend,
            ..fb_config::Workbench::default()
        };
        assert_eq!(enabled(role, &config), expected);
    }

    fn secret() -> Arc<SecretBox> {
        Arc::new(SecretBox::new(&[3u8; 32]).unwrap())
    }

    #[tokio::test]
    async fn a_claude_token_is_kept_sealed_and_read_back() {
        let kept = Arc::new(std::sync::Mutex::new(String::new()));
        let mut store = fb_storage::MockClaudeTokenStore::new();
        let written = kept.clone();
        store
            .expect_save_claude_token()
            .returning(move |_, sealed| {
                *written.lock().unwrap() = sealed.to_owned();
                Ok(())
            });
        let read = kept.clone();
        store
            .expect_claude_token()
            .returning(move |_| Ok(Some(read.lock().unwrap().clone())));
        let tokens = SealedClaudeTokens {
            store: Arc::new(store),
            secret: secret(),
        };

        tokens
            .save("ana", &Token::new("sk-ant-oat01-abc"))
            .await
            .unwrap();

        assert!(!kept.lock().unwrap().contains("sk-ant"));
        assert_eq!(
            tokens.token("ana").await.unwrap().unwrap().expose(),
            "sk-ant-oat01-abc"
        );
    }

    fn connection(secret: &SecretBox, id: &str, token: &str, at: i64) -> GitHubConnection {
        GitHubConnection {
            id: id.into(),
            github_id: at,
            login: format!("login-{id}"),
            token_sealed: secret.encrypt(token.as_bytes()).unwrap(),
            created_by: "ana".into(),
            created_at: DateTime::<Utc>::from_timestamp(1_700_000_000 + at, 0).unwrap(),
        }
    }

    fn store(connections: Vec<GitHubConnection>) -> Arc<MockGitHubConnectionStore> {
        let mut store = MockGitHubConnectionStore::new();
        store
            .expect_list_github_connections()
            .returning(move || Ok(connections.clone()));
        Arc::new(store)
    }

    #[tokio::test]
    async fn the_token_is_the_most_recent_connections_opened() {
        let secret = secret();
        let store = store(vec![
            connection(&secret, "old", "gho_old", 1),
            connection(&secret, "new", "gho_new", 9),
            connection(&secret, "mid", "gho_mid", 5),
        ]);
        let connections = GitHubConnections::new(store, secret);

        let token = connections.token(Agent::Copilot, "ana").await.unwrap();

        assert_eq!(token.unwrap().expose(), "gho_new");
    }

    #[tokio::test]
    async fn without_a_connection_there_is_no_token() {
        let connections = GitHubConnections::new(store(Vec::new()), secret());
        assert!(
            connections
                .token(Agent::Copilot, "ana")
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_token_sealed_with_another_key_is_an_error_that_does_not_leak_it() {
        let other = SecretBox::new(&[9u8; 32]).unwrap();
        let store = store(vec![connection(&other, "x", "gho_secret", 1)]);
        let connections = GitHubConnections::new(store, secret());

        let err = connections.token(Agent::Copilot, "ana").await.unwrap_err();

        assert!(!err.to_string().contains("gho_secret"));
        assert_eq!(
            err.to_string(),
            "the GitHub token of connection login-x cannot be opened: decrypt: message authentication failed"
        );
    }

    #[tokio::test]
    async fn a_token_that_is_not_text_names_its_connection_and_never_shows_the_bytes() {
        let secret = secret();
        let mut sealed = connection(&secret, "x", "", 1);
        sealed.token_sealed = secret.encrypt(b"gho_\xff\xfe").unwrap();
        let connections = GitHubConnections::new(store(vec![sealed]), secret);

        let err = connections.token(Agent::Copilot, "ana").await.unwrap_err();

        assert_eq!(
            err.to_string(),
            "the GitHub token of connection login-x is not text: invalid utf-8 sequence of 1 bytes from index 4"
        );
    }

    #[tokio::test]
    async fn a_failing_store_is_an_error_that_says_what_was_attempted() {
        let mut store = MockGitHubConnectionStore::new();
        store
            .expect_list_github_connections()
            .returning(|| Err(fb_storage::Error::NotFound("github connection")));
        let connections = GitHubConnections::new(Arc::new(store), secret());
        let err = connections.token(Agent::Copilot, "ana").await.unwrap_err();
        assert!(
            err.to_string().starts_with("list the GitHub connections: "),
            "{err}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn diagnoses_are_examined_and_recovered_until_shutdown() {
        let mut diagnoses = fb_storage::MockDiagnoses::new();
        diagnoses
            .expect_claim_diagnosis()
            .times(1..)
            .returning(|| Ok(None));
        diagnoses
            .expect_lose_diagnoses()
            .times(1..)
            .returning(|_, _| Ok(0));
        let doctor = fb_engine::doctor::Doctor {
            diagnoses: Arc::new(diagnoses),
            units: Arc::new(fb_storage::MockUnitStore::new()),
            factories: Arc::new(fb_storage::MockFactoryStore::new()),
            runs: Arc::new(fb_storage::MockUnitRuns::new()),
            journal: Arc::new(fb_storage::MockUnitJournal::new()),
            providers: Arc::new(fb_plugins::Registry::new()),
            sandbox: None,
            claude: Arc::new(fb_workbench::MockClaudeTokens::new()),
            image: "img".into(),
            limit: Duration::from_secs(60),
            lost_after: Duration::from_secs(90),
        };
        let shutdown = CancellationToken::new();
        let running = tokio::spawn(run_doctor(Arc::new(doctor), shutdown.clone()));
        tokio::time::sleep(IDLE).await;
        shutdown.cancel();
        running.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn the_lines_are_run_and_recovered_until_shutdown() {
        let mut runs = fb_storage::MockUnitRuns::new();
        runs.expect_claim_run()
            .times(RUNS_AT_ONCE..)
            .returning(|_| Ok(None));
        runs.expect_lose_runs()
            .times(1..)
            .returning(|_, _| Ok(Vec::new()));
        let executor = Arc::new(Executor {
            runs: Arc::new(runs),
            journal: Arc::new(fb_storage::MockUnitJournal::new()),
            units: Arc::new(fb_storage::MockUnitStore::new()),
            factories: Arc::new(fb_storage::MockFactoryStore::new()),
            projects: Arc::new(fb_storage::MockProjectStore::new()),
            sandbox: Arc::new(fb_workbench::MockSandbox::new()),
            checkout: Arc::new(fb_workbench::MockCheckout::new()),
            publisher: Arc::new(fb_workbench::MockPublisher::new()),
            connections: Arc::new(fb_workbench::MockConnections::new()),
            claude: Arc::new(fb_workbench::MockClaudeTokens::new()),
            settings: factory::Settings {
                image: "img".into(),
                allowed_domains: Vec::new(),
                run_limit: Duration::from_secs(60),
                report_every: Duration::from_secs(5),
                lost_after: Duration::from_secs(60),
            },
        });
        let shutdown = CancellationToken::new();
        let running = tokio::spawn(run_lines(executor, shutdown.clone()));
        tokio::time::sleep(IDLE).await;
        shutdown.cancel();
        running.await.unwrap();
    }
}
