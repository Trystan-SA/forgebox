use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use fb_crypto::SecretBox;
use fb_engine::terminals::Terminals;
use fb_engine::workbench::{Service, Settings, Workbench};
use fb_storage::{GitHubConnectionStore, PgStore};
use fb_vm::{Container, GitCheckout};
use fb_workbench::{Agent, Connections, Error, Sandbox, Token};
use tokio_util::sync::CancellationToken;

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
            .map_err(|err| Error::Backend(err.to_string()))?;
        let Some(latest) = connections.into_iter().max_by_key(|c| c.created_at) else {
            return Ok(None);
        };
        let plain = self
            .secret
            .decrypt(&latest.token_sealed)
            .map_err(|_| Error::Backend("the GitHub token cannot be opened".into()))?;
        String::from_utf8(plain)
            .map(|token| Some(Token::new(token)))
            .map_err(|_| Error::Backend("the GitHub token is not text".into()))
    }
}

pub fn service(
    store: &Arc<PgStore>,
    secret: Arc<SecretBox>,
    config: &fb_config::Workbench,
) -> Arc<Service> {
    let sandbox: Arc<dyn Sandbox> = Arc::new(Container::default());
    let connections: Arc<dyn Connections> = Arc::new(GitHubConnections::new(store.clone(), secret));
    let workbench = Arc::new(Workbench::new(
        store.clone(),
        store.clone(),
        store.clone(),
        sandbox.clone(),
        Arc::new(GitCheckout::default()),
        connections.clone(),
        Settings {
            image: config.image.clone(),
            allowed_domains: config.allowed_domains.clone(),
            timeouts: None,
        },
    ));
    Arc::new(Service {
        workbench,
        terminals: Terminals::new(sandbox.clone(), connections),
        store: store.clone(),
        sandbox,
    })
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

    fn secret() -> Arc<SecretBox> {
        Arc::new(SecretBox::new(&[3u8; 32]).unwrap())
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
    }

    #[tokio::test]
    async fn a_failing_store_is_an_error() {
        let mut store = MockGitHubConnectionStore::new();
        store
            .expect_list_github_connections()
            .returning(|| Err(fb_storage::Error::NotFound("github connection")));
        let connections = GitHubConnections::new(Arc::new(store), secret());
        assert!(connections.token(Agent::Copilot, "ana").await.is_err());
    }
}
