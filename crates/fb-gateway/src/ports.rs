//! The gateway's views of its collaborators, as traits so the handlers can be
//! tested without PostgreSQL, a worker or a real event bus (specs 7.3.2: mock
//! via traits only). The concrete implementations are the ForgeBox crates.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use fb_auth::Role;
use fb_events::Event;
use fb_github::{Account, Conversion, Device, Repository, Secret, Sign};
use fb_sdk::{
    AgentStore, AppStore, AutomationStore, BrainFile, BrainFileWithMeta, BrainGraph, BrainRecord,
    BrainStore, DreamProposal, DreamProposalStatus, ProviderStore, SessionStore, TaskStore,
    UserStore,
};
use fb_storage::{FactoryStore, ProjectStore, SignIn, SignInStore, UnitStore};
use tokio::sync::mpsc;

/// Boxed error of a collaborator whose failures the handlers only log.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Every store the REST handlers use. Blanket-implemented, so any type that
/// implements the `fb-sdk` store traits (`fb_storage::PgStore`) is a `Store`.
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

pub trait Work: UnitStore + FactoryStore + ProjectStore {}

#[async_trait]
pub trait WorkbenchApi: Send + Sync {
    async fn start(
        &self,
        unit_id: &str,
        user_id: &str,
        agent: fb_workbench::Agent,
    ) -> Result<fb_storage::workbench::Session, fb_engine::workbench::StartError>;

    async fn stop(
        &self,
        unit_id: &str,
        user_id: &str,
    ) -> Result<fb_storage::workbench::Session, fb_engine::workbench::StopError>;

    async fn session_of_unit(
        &self,
        unit_id: &str,
    ) -> fb_storage::Result<Option<fb_storage::workbench::Session>>;

    async fn session(&self, id: &str)
    -> fb_storage::Result<Option<fb_storage::workbench::Session>>;

    async fn attach(
        &self,
        session: &fb_storage::workbench::Session,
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

    async fn stop(
        &self,
        unit_id: &str,
        user_id: &str,
    ) -> Result<fb_storage::workbench::Session, fb_engine::workbench::StopError> {
        self.workbench.stop(unit_id, user_id).await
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

    async fn attach(
        &self,
        session: &fb_storage::workbench::Session,
    ) -> Result<fb_engine::terminals::Attachment, fb_engine::terminals::AttachError> {
        self.terminals.attach(session).await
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

impl<T> Work for T where T: UnitStore + FactoryStore + ProjectStore {}

/// Maps a `fbtask_…` bearer token to the user it was issued for (specs 5.3.0).
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait TaskTokenResolver: Send + Sync {
    /// The user id, or `None` for an unknown, expired or revoked token.
    async fn resolve(&self, token: &str) -> Result<Option<String>, BoxError>;
}

#[async_trait]
impl TaskTokenResolver for fb_tasktoken::TokenStore {
    async fn resolve(&self, token: &str) -> Result<Option<String>, BoxError> {
        let claims = fb_tasktoken::TokenStore::resolve(self, token).await?;
        Ok(claims.map(|c| c.user_id))
    }
}

/// Publishes an event to every replica (specs 14.3.4).
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait EventPublisher: Send + Sync {
    /// Hands the event to the bus. Delivery is asynchronous and lossy.
    async fn publish(&self, event: &Event) -> Result<(), BoxError>;
}

#[async_trait]
impl EventPublisher for fb_events::Bus {
    async fn publish(&self, event: &Event) -> Result<(), BoxError> {
        Ok(fb_events::Bus::publish(self, event).await?)
    }
}

/// The receiving end the WebSocket hub drains.
#[async_trait]
pub trait EventSource: Send {
    /// The next event; `None` once the bus is gone.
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

/// Per-task VM overrides of `POST /api/v1/tasks`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunOptions {
    /// Guest memory in MB; 0 is the default.
    pub memory_mb: i64,
    /// Guest vCPUs; 0 is the default.
    pub vcpus: i64,
    /// Per-task timeout; `None` is the default.
    pub timeout: Option<Duration>,
    /// Whether the guest gets network access.
    pub network_access: bool,
}

/// A task that was just recorded and may be run by this process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchRequest {
    /// Id of the pending task.
    pub task_id: String,
    /// Owner of the task.
    pub user_id: String,
    /// Event audience (the WebSocket fan-out key of the requester); empty
    /// means nobody is told.
    pub audience: String,
    /// VM overrides.
    pub options: RunOptions,
}

/// Starts the run of a task this process should run itself. The gateway only
/// records the task (specs 14.3.3); a dispatcher is the in-process worker of
/// the default single-binary deployment (specs 14.3.2) and is absent in a
/// gateway-only role.
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait TaskDispatcher: Send + Sync {
    /// Returns as soon as the run is scheduled.
    async fn dispatch(&self, request: DispatchRequest);
}

/// The brain operations of the brain handlers: `fb_brain::Service` for
/// writes and search, `BrainStore` for plain reads.
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait BrainApi: Send + Sync {
    /// The brain of an agent, created on first use.
    async fn get_or_create_brain(&self, agent_id: &str) -> Result<BrainRecord, BoxError>;
    /// Active files of a brain.
    async fn list_files(&self, brain_id: &str) -> Result<Vec<BrainFile>, BoxError>;
    /// Creates a file (embedding, links, graph).
    async fn create_file(
        &self,
        brain_id: &str,
        title: &str,
        content: &str,
        created_by: &str,
    ) -> Result<BrainFile, BoxError>;
    /// One file. `fb_sdk::Error::NotFound` when missing.
    async fn get_file(&self, file_id: &str) -> Result<BrainFile, fb_sdk::Error>;
    /// Rewrites a file.
    async fn update_file(
        &self,
        file_id: &str,
        title: &str,
        content: &str,
    ) -> Result<BrainFile, BoxError>;
    /// Archives a file and recomputes the graph.
    async fn delete_file(&self, file_id: &str) -> Result<(), BoxError>;
    /// Archives a file in the store only (what applying a dream does).
    async fn delete_file_in_store(&self, file_id: &str) -> Result<(), BoxError>;
    /// The stored graph of a brain, if one was computed.
    async fn get_graph(&self, brain_id: &str) -> Result<BrainGraph, BoxError>;
    /// Computes (and stores) the graph.
    async fn compute_graph(&self, brain_id: &str) -> Result<BrainGraph, BoxError>;
    /// Semantic search.
    async fn search(
        &self,
        brain_id: &str,
        query: &str,
        limit: i64,
    ) -> Result<Vec<BrainFileWithMeta>, BoxError>;
    /// Dream proposals of a brain.
    async fn list_dream_proposals(&self, brain_id: &str) -> Result<Vec<DreamProposal>, BoxError>;
    /// One proposal. `fb_sdk::Error::NotFound` when missing.
    async fn get_dream_proposal(&self, id: &str) -> Result<DreamProposal, fb_sdk::Error>;
    /// Resolves a proposal.
    async fn update_dream_proposal_status(
        &self,
        id: &str,
        status: DreamProposalStatus,
        resolved_by: &str,
    ) -> Result<(), BoxError>;
}

/// [`BrainApi`] over the real brain service and store.
pub struct LiveBrain {
    service: Arc<fb_brain::Service>,
    store: Arc<dyn BrainStore>,
}

impl LiveBrain {
    /// Wraps the service and the store it was built on.
    pub fn new(service: Arc<fb_brain::Service>, store: Arc<dyn BrainStore>) -> Self {
        Self { service, store }
    }
}

#[async_trait]
impl BrainApi for LiveBrain {
    async fn get_or_create_brain(&self, agent_id: &str) -> Result<BrainRecord, BoxError> {
        Ok(self.service.get_or_create_brain(agent_id).await?)
    }

    async fn list_files(&self, brain_id: &str) -> Result<Vec<BrainFile>, BoxError> {
        Ok(self.store.list_files(brain_id).await?)
    }

    async fn create_file(
        &self,
        brain_id: &str,
        title: &str,
        content: &str,
        created_by: &str,
    ) -> Result<BrainFile, BoxError> {
        Ok(self
            .service
            .create_file(brain_id, title, content, created_by)
            .await?)
    }

    async fn get_file(&self, file_id: &str) -> Result<BrainFile, fb_sdk::Error> {
        self.store.get_file(file_id).await
    }

    async fn update_file(
        &self,
        file_id: &str,
        title: &str,
        content: &str,
    ) -> Result<BrainFile, BoxError> {
        Ok(self.service.update_file(file_id, title, content).await?)
    }

    async fn delete_file(&self, file_id: &str) -> Result<(), BoxError> {
        Ok(self.service.delete_file(file_id).await?)
    }

    async fn delete_file_in_store(&self, file_id: &str) -> Result<(), BoxError> {
        Ok(self.store.delete_file(file_id).await?)
    }

    async fn get_graph(&self, brain_id: &str) -> Result<BrainGraph, BoxError> {
        Ok(self.store.get_graph(brain_id).await?)
    }

    async fn compute_graph(&self, brain_id: &str) -> Result<BrainGraph, BoxError> {
        Ok(self.service.compute_graph(brain_id).await?)
    }

    async fn search(
        &self,
        brain_id: &str,
        query: &str,
        limit: i64,
    ) -> Result<Vec<BrainFileWithMeta>, BoxError> {
        Ok(self.service.search(brain_id, query, limit).await?)
    }

    async fn list_dream_proposals(&self, brain_id: &str) -> Result<Vec<DreamProposal>, BoxError> {
        Ok(self.store.list_dream_proposals(brain_id).await?)
    }

    async fn get_dream_proposal(&self, id: &str) -> Result<DreamProposal, fb_sdk::Error> {
        self.store.get_dream_proposal(id).await
    }

    async fn update_dream_proposal_status(
        &self,
        id: &str,
        status: DreamProposalStatus,
        resolved_by: &str,
    ) -> Result<(), BoxError> {
        Ok(self
            .store
            .update_dream_proposal_status(id, status, resolved_by)
            .await?)
    }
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
