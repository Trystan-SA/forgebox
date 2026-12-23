use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use fb_auth::Role;
use fb_engine::claude::ConnectError;
use fb_events::Event;
use fb_github::{Account, Conversion, Device, Repository, Secret, Sign};
use fb_sdk::{
    AgentStore, AppStore, AutomationStore, ProviderStore, SessionStore, TaskStore, UserStore,
};
use fb_storage::{
    CommandStore, Diagnoses, FactoryStore, ProjectStore, SignIn, SignInStore, SkillStore,
    UnitJournal, UnitRuns, UnitStore,
};
use tokio::sync::mpsc;

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

pub trait Store:
    TaskStore + SessionStore + UserStore + AppStore + AutomationStore + ProviderStore + AgentStore
{
}

impl<T> Store for T where
    T: TaskStore
        + SessionStore
        + UserStore
        + AppStore
        + AutomationStore
        + ProviderStore
        + AgentStore
{
}

pub trait Work:
    UnitStore
    + UnitJournal
    + UnitRuns
    + FactoryStore
    + ProjectStore
    + SkillStore
    + CommandStore
    + Diagnoses
{
}

#[async_trait]
pub trait WorkbenchApi: Send + Sync {
    async fn start(
        &self,
        unit_id: &str,
        user_id: &str,
        agent: fb_workbench::Agent,
    ) -> Result<fb_storage::workbench::Session, fb_engine::workbench::StartError>;
    async fn preview(
        &self,
        unit_id: &str,
        user_id: &str,
    ) -> Result<fb_storage::workbench::Session, fb_engine::workbench::StartError>;

    async fn stop(
        &self,
        unit_id: &str,
        user_id: &str,
    ) -> Result<fb_storage::workbench::Session, fb_engine::workbench::StopError>;

    async fn delete(
        &self,
        unit_id: &str,
        user_id: &str,
    ) -> Result<(), fb_engine::workbench::DeleteError>;

    async fn session_of_unit(
        &self,
        unit_id: &str,
    ) -> fb_storage::Result<Option<fb_storage::workbench::Session>>;

    async fn session(&self, id: &str)
    -> fb_storage::Result<Option<fb_storage::workbench::Session>>;

    fn boot_log(&self, session_id: &str) -> String;

    async fn claude_signed_in(&self, user_id: &str) -> Result<bool, fb_workbench::Error>;
    async fn claude_start(&self, user_id: &str) -> Result<String, ConnectError>;
    async fn claude_finish(&self, user_id: &str, code: &str) -> Result<(), ConnectError>;
    async fn claude_paste(&self, user_id: &str, token: &str) -> Result<(), ConnectError>;
    async fn claude_disconnect(&self, user_id: &str) -> Result<(), fb_workbench::Error>;

    async fn terminals(&self, session_id: &str) -> Vec<fb_engine::terminals::Info>;

    async fn offered(
        &self,
        session: &fb_storage::workbench::Session,
    ) -> Result<Vec<fb_engine::terminals::Offered>, fb_engine::terminals::AttachError>;

    async fn open_terminal(
        &self,
        session: &fb_storage::workbench::Session,
        kind: fb_workbench::Kind,
    ) -> Result<fb_engine::terminals::Info, fb_engine::terminals::AttachError>;

    async fn run_command(
        &self,
        session: &fb_storage::workbench::Session,
        command: &fb_workbench::Command,
    ) -> Result<fb_engine::terminals::Info, fb_engine::terminals::AttachError>;

    async fn close_terminal(&self, session_id: &str, terminal_id: &str) -> bool;

    async fn attach(
        &self,
        session: &fb_storage::workbench::Session,
        terminal_id: &str,
    ) -> Result<fb_engine::terminals::Attachment, fb_engine::terminals::AttachError>;

    async fn address(
        &self,
        session: &fb_storage::workbench::Session,
        port: u16,
    ) -> Result<std::net::SocketAddr, fb_workbench::Error>;
}

#[async_trait]
impl WorkbenchApi for fb_engine::workbench::Service {
    async fn start(
        &self,
        unit_id: &str,
        user_id: &str,
        agent: fb_workbench::Agent,
    ) -> Result<fb_storage::workbench::Session, fb_engine::workbench::StartError> {
        self.workbench.start(unit_id, user_id, agent).await
    }

    async fn preview(
        &self,
        unit_id: &str,
        user_id: &str,
    ) -> Result<fb_storage::workbench::Session, fb_engine::workbench::StartError> {
        self.workbench.preview(unit_id, user_id).await
    }

    async fn stop(
        &self,
        unit_id: &str,
        user_id: &str,
    ) -> Result<fb_storage::workbench::Session, fb_engine::workbench::StopError> {
        let stopped = self.workbench.stop(unit_id, user_id).await?;
        self.terminals.close_all(&stopped.id).await;
        Ok(stopped)
    }

    async fn delete(
        &self,
        unit_id: &str,
        user_id: &str,
    ) -> Result<(), fb_engine::workbench::DeleteError> {
        if let Some(stopped) = self.workbench.delete(unit_id, user_id).await? {
            self.terminals.close_all(&stopped.id).await;
        }
        Ok(())
    }

    async fn session_of_unit(
        &self,
        unit_id: &str,
    ) -> fb_storage::Result<Option<fb_storage::workbench::Session>> {
        self.store.session_of_unit(unit_id).await
    }

    async fn session(
        &self,
        id: &str,
    ) -> fb_storage::Result<Option<fb_storage::workbench::Session>> {
        self.store.get_session(id).await
    }

    fn boot_log(&self, session_id: &str) -> String {
        self.workbench.log().read(session_id)
    }

    async fn terminals(&self, session_id: &str) -> Vec<fb_engine::terminals::Info> {
        self.terminals.list(session_id).await
    }

    async fn offered(
        &self,
        session: &fb_storage::workbench::Session,
    ) -> Result<Vec<fb_engine::terminals::Offered>, fb_engine::terminals::AttachError> {
        self.terminals.offered(session).await
    }

    async fn claude_signed_in(&self, user_id: &str) -> Result<bool, fb_workbench::Error> {
        self.claude.connected(user_id).await
    }

    async fn claude_start(&self, user_id: &str) -> Result<String, ConnectError> {
        self.claude.start(user_id).await
    }

    async fn claude_finish(&self, user_id: &str, code: &str) -> Result<(), ConnectError> {
        self.claude.finish(user_id, code).await
    }

    async fn claude_paste(&self, user_id: &str, token: &str) -> Result<(), ConnectError> {
        self.claude.paste(user_id, token).await
    }

    async fn claude_disconnect(&self, user_id: &str) -> Result<(), fb_workbench::Error> {
        self.claude.disconnect(user_id).await
    }

    async fn open_terminal(
        &self,
        session: &fb_storage::workbench::Session,
        kind: fb_workbench::Kind,
    ) -> Result<fb_engine::terminals::Info, fb_engine::terminals::AttachError> {
        fb_engine::workbench::Service::open_terminal(self, session, kind).await
    }

    async fn run_command(
        &self,
        session: &fb_storage::workbench::Session,
        command: &fb_workbench::Command,
    ) -> Result<fb_engine::terminals::Info, fb_engine::terminals::AttachError> {
        fb_engine::workbench::Service::run_command(self, session, command).await
    }

    async fn close_terminal(&self, session_id: &str, terminal_id: &str) -> bool {
        self.terminals.close(session_id, terminal_id).await
    }

    async fn attach(
        &self,
        session: &fb_storage::workbench::Session,
        terminal_id: &str,
    ) -> Result<fb_engine::terminals::Attachment, fb_engine::terminals::AttachError> {
        self.terminals.attach(session, terminal_id).await
    }

    async fn address(
        &self,
        session: &fb_storage::workbench::Session,
        port: u16,
    ) -> Result<std::net::SocketAddr, fb_workbench::Error> {
        self.sandbox.address(&session.sandbox_id, port).await
    }
}

#[async_trait]
pub trait GitHub: Send + Sync {
    async fn convert(&self, code: &str) -> Result<Conversion, fb_github::Error>;

    async fn repositories(
        &self,
        client_id: &str,
        pem: &Secret,
    ) -> Result<Vec<Repository>, fb_github::Error>;

    async fn start_device(&self, client_id: &str) -> Result<Device, fb_github::Error>;

    async fn poll_device(
        &self,
        client_id: &str,
        device_code: &Secret,
    ) -> Result<Sign, fb_github::Error>;

    async fn account(&self, token: &Secret) -> Result<Account, fb_github::Error>;

    async fn user_repositories(&self, token: &Secret) -> Result<Vec<Repository>, fb_github::Error>;
}

#[async_trait]
impl GitHub for fb_github::Client {
    async fn convert(&self, code: &str) -> Result<Conversion, fb_github::Error> {
        Self::convert(self, code).await
    }

    async fn repositories(
        &self,
        client_id: &str,
        pem: &Secret,
    ) -> Result<Vec<Repository>, fb_github::Error> {
        Self::repositories(self, client_id, pem).await
    }

    async fn start_device(&self, client_id: &str) -> Result<Device, fb_github::Error> {
        Self::start_device(self, client_id).await
    }

    async fn poll_device(
        &self,
        client_id: &str,
        device_code: &Secret,
    ) -> Result<Sign, fb_github::Error> {
        Self::poll_device(self, client_id, device_code).await
    }

    async fn account(&self, token: &Secret) -> Result<Account, fb_github::Error> {
        Self::account(self, token).await
    }

    async fn user_repositories(&self, token: &Secret) -> Result<Vec<Repository>, fb_github::Error> {
        Self::user_repositories(self, token).await
    }
}

impl<T> Work for T where
    T: UnitStore
        + UnitJournal
        + UnitRuns
        + FactoryStore
        + ProjectStore
        + SkillStore
        + CommandStore
        + Diagnoses
{
}

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait TaskTokenResolver: Send + Sync {
    async fn resolve(&self, token: &str) -> Result<Option<String>, BoxError>;
}

#[async_trait]
impl TaskTokenResolver for fb_tasktoken::TokenStore {
    async fn resolve(&self, token: &str) -> Result<Option<String>, BoxError> {
        let claims = fb_tasktoken::TokenStore::resolve(self, token).await?;
        Ok(claims.map(|c| c.user_id))
    }
}

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait EventPublisher: Send + Sync {
    async fn publish(&self, event: &Event) -> Result<(), BoxError>;
}

#[async_trait]
impl EventPublisher for fb_events::Bus {
    async fn publish(&self, event: &Event) -> Result<(), BoxError> {
        Ok(fb_events::Bus::publish(self, event).await?)
    }
}

#[async_trait]
pub trait EventSource: Send {
    async fn recv(&mut self) -> Option<Event>;
}

#[async_trait]
impl EventSource for fb_events::Subscription {
    async fn recv(&mut self) -> Option<Event> {
        fb_events::Subscription::recv(self).await
    }
}

#[async_trait]
impl EventSource for mpsc::Receiver<Event> {
    async fn recv(&mut self) -> Option<Event> {
        mpsc::Receiver::recv(self).await
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunOptions {
    pub memory_mb: i64,
    pub vcpus: i64,
    pub timeout: Option<Duration>,
    pub network_access: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchRequest {
    pub task_id: String,
    pub user_id: String,
    pub audience: String,
    pub options: RunOptions,
}

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait TaskDispatcher: Send + Sync {
    async fn dispatch(&self, request: DispatchRequest);
}

pub const SIGN_IN_LIFETIME_DAYS: i64 = 30;

#[async_trait]
pub trait Accounts: Send + Sync {
    async fn sign_in(&self, user_id: &str, token: &str) -> Result<(), BoxError>;

    async fn role(&self, token: &str) -> Result<Option<Role>, BoxError>;
}

pub struct StoreAccounts {
    sign_ins: Arc<dyn SignInStore>,
    users: Arc<dyn UserStore>,
}

impl StoreAccounts {
    #[must_use]
    pub fn new(sign_ins: Arc<dyn SignInStore>, users: Arc<dyn UserStore>) -> Self {
        Self { sign_ins, users }
    }

    pub async fn role_at(&self, token: &str, now: DateTime<Utc>) -> Result<Option<Role>, BoxError> {
        let Some(sign_in) = self
            .sign_ins
            .find_sign_in(&fb_auth::token_hash(token))
            .await?
        else {
            return Ok(None);
        };
        if sign_in.expires_at <= now {
            return Ok(None);
        }
        match self.users.get_user(&sign_in.user_id).await {
            Ok(user) if !user.disabled => Ok(Some(Role::parse(&user.role))),
            Ok(_) | Err(fb_sdk::Error::NotFound(_)) => Ok(None),
            Err(err) => Err(Box::new(err)),
        }
    }
}

#[async_trait]
impl Accounts for StoreAccounts {
    async fn sign_in(&self, user_id: &str, token: &str) -> Result<(), BoxError> {
        let now = Utc::now();
        self.sign_ins
            .create_sign_in(&SignIn {
                token_hash: fb_auth::token_hash(token),
                user_id: user_id.to_owned(),
                created_at: now,
                expires_at: now + chrono::Duration::days(SIGN_IN_LIFETIME_DAYS),
            })
            .await?;
        Ok(())
    }

    async fn role(&self, token: &str) -> Result<Option<Role>, BoxError> {
        self.role_at(token, Utc::now()).await
    }
}
