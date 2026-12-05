//! In-memory stand-ins for the stores, and a harness that drives the router.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use fb_events::Event;
use fb_sdk::{
    AgentFilter, AgentRecord, AgentStore, AppFilter, AppRecord, AppStore, AutomationFilter,
    AutomationRecord, AutomationStore, Error, Message, ProviderRecord, ProviderStore, Result,
    SessionFilter, SessionRecord, SessionStore, TaskFilter, TaskRecord, TaskStore, UserRecord,
    UserStore,
};
use http_body_util::BodyExt;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

use crate::dashboard::Dashboard;
use crate::ports::{BrainApi, TaskDispatcher, TaskTokenResolver};
use crate::server::Server;
use crate::state::Deps;

/// Records of every kind, plus switches to make the store fail.
#[derive(Default)]
pub struct MemStore {
    state: Mutex<State>,
    /// Every call fails with a database error.
    pub fail: AtomicBool,
    /// Only `create_provider` fails.
    pub fail_create_provider: AtomicBool,
}

#[derive(Default)]
pub struct State {
    pub tasks: Vec<TaskRecord>,
    pub sessions: Vec<SessionRecord>,
    pub users: Vec<UserRecord>,
    pub apps: Vec<AppRecord>,
    pub automations: Vec<AutomationRecord>,
    pub providers: Vec<ProviderRecord>,
    pub agents: Vec<AgentRecord>,
    pub task_filters: Vec<TaskFilter>,
    pub agent_filters: Vec<AgentFilter>,
}

impl MemStore {
    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn check(&self) -> Result<()> {
        if self.fail.load(Ordering::SeqCst) {
            Err(Error::other("database is down"))
        } else {
            Ok(())
        }
    }
}

fn missing(what: &str) -> Error {
    Error::NotFound(what.to_owned())
}

#[async_trait]
impl TaskStore for MemStore {
    async fn create_task(&self, task: &TaskRecord) -> Result<()> {
        self.check()?;
        self.lock().tasks.push(task.clone());
        Ok(())
    }
    async fn get_task(&self, id: &str) -> Result<TaskRecord> {
        self.check()?;
        self.lock()
            .tasks
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .ok_or_else(|| missing("task"))
    }
    async fn update_task(&self, task: &TaskRecord) -> Result<()> {
        self.check()?;
        let mut st = self.lock();
        if let Some(slot) = st.tasks.iter_mut().find(|t| t.id == task.id) {
            *slot = task.clone();
        }
        Ok(())
    }
    async fn list_tasks(&self, filter: &TaskFilter) -> Result<Vec<TaskRecord>> {
        self.check()?;
        let mut st = self.lock();
        st.task_filters.push(filter.clone());
        Ok(st
            .tasks
            .iter()
            .filter(|t| filter.user_id.as_ref().is_none_or(|u| &t.user_id == u))
            .cloned()
            .collect())
    }
}

#[async_trait]
impl SessionStore for MemStore {
    async fn create_session(&self, session: &SessionRecord) -> Result<()> {
        self.check()?;
        self.lock().sessions.push(session.clone());
        Ok(())
    }
    async fn get_session(&self, id: &str) -> Result<SessionRecord> {
        self.check()?;
        self.lock()
            .sessions
            .iter()
            .find(|s| s.id == id)
            .cloned()
            .ok_or_else(|| missing("session"))
    }
    async fn update_session(&self, _session: &SessionRecord) -> Result<()> {
        self.check()
    }
    async fn list_sessions(&self, filter: &SessionFilter) -> Result<Vec<SessionRecord>> {
        self.check()?;
        Ok(self
            .lock()
            .sessions
            .iter()
            .filter(|s| filter.user_id.as_ref().is_none_or(|u| &s.user_id == u))
            .cloned()
            .collect())
    }
    async fn append_message(&self, _session_id: &str, _msg: &Message) -> Result<()> {
        self.check()
    }
    async fn get_transcript(&self, _session_id: &str) -> Result<Vec<Message>> {
        self.check()?;
        Ok(Vec::new())
    }
}

#[async_trait]
impl UserStore for MemStore {
    async fn get_user(&self, id: &str) -> Result<UserRecord> {
        self.check()?;
        self.lock()
            .users
            .iter()
            .find(|u| u.id == id)
            .cloned()
            .ok_or_else(|| missing("user"))
    }
    async fn get_user_by_email(&self, email: &str) -> Result<UserRecord> {
        self.check()?;
        self.lock()
            .users
            .iter()
            .find(|u| u.email == email)
            .cloned()
            .ok_or_else(|| missing("user"))
    }
    async fn create_user(&self, user: &UserRecord) -> Result<()> {
        self.check()?;
        self.lock().users.push(user.clone());
        Ok(())
    }
    async fn list_users(&self) -> Result<Vec<UserRecord>> {
        self.check()?;
        Ok(self.lock().users.clone())
    }
    async fn count_users(&self) -> Result<i64> {
        self.check()?;
        Ok(i64::try_from(self.lock().users.len()).unwrap())
    }
}

#[async_trait]
impl AppStore for MemStore {
    async fn create_app(&self, app: &AppRecord) -> Result<()> {
        self.check()?;
        self.lock().apps.push(app.clone());
        Ok(())
    }
    async fn get_app(&self, id: &str) -> Result<AppRecord> {
        self.check()?;
        self.lock()
            .apps
            .iter()
            .find(|a| a.id == id)
            .cloned()
            .ok_or_else(|| missing("app"))
    }
    async fn update_app(&self, app: &AppRecord) -> Result<()> {
        self.check()?;
        let mut st = self.lock();
        if let Some(slot) = st.apps.iter_mut().find(|a| a.id == app.id) {
            *slot = app.clone();
        }
        Ok(())
    }
    async fn delete_app(&self, id: &str) -> Result<()> {
        self.check()?;
        self.lock().apps.retain(|a| a.id != id);
        Ok(())
    }
    async fn list_apps(&self, filter: &AppFilter) -> Result<Vec<AppRecord>> {
        self.check()?;
        Ok(self
            .lock()
            .apps
            .iter()
            .filter(|a| filter.user_id.as_ref().is_none_or(|u| &a.created_by == u))
            .cloned()
            .collect())
    }
}

#[async_trait]
impl AutomationStore for MemStore {
    async fn create_automation(&self, automation: &AutomationRecord) -> Result<()> {
        self.check()?;
        self.lock().automations.push(automation.clone());
        Ok(())
    }
    async fn get_automation(&self, id: &str) -> Result<AutomationRecord> {
        self.check()?;
        self.lock()
            .automations
            .iter()
            .find(|a| a.id == id)
            .cloned()
            .ok_or_else(|| missing("automation"))
    }
    async fn update_automation(&self, automation: &AutomationRecord) -> Result<()> {
        self.check()?;
        let mut st = self.lock();
        if let Some(slot) = st.automations.iter_mut().find(|a| a.id == automation.id) {
            *slot = automation.clone();
        }
        Ok(())
    }
    async fn delete_automation(&self, id: &str) -> Result<()> {
        self.check()?;
        self.lock().automations.retain(|a| a.id != id);
        Ok(())
    }
    async fn list_automations(&self, filter: &AutomationFilter) -> Result<Vec<AutomationRecord>> {
        self.check()?;
        Ok(self
            .lock()
            .automations
            .iter()
            .filter(|a| filter.user_id.as_ref().is_none_or(|u| &a.created_by == u))
            .cloned()
            .collect())
    }
}

#[async_trait]
impl ProviderStore for MemStore {
    async fn create_provider(&self, p: &ProviderRecord) -> Result<()> {
        self.check()?;
        if self.fail_create_provider.load(Ordering::SeqCst) {
            return Err(Error::other("insert failed"));
        }
        self.lock().providers.push(p.clone());
        Ok(())
    }
    async fn get_provider(&self, id: &str) -> Result<ProviderRecord> {
        self.check()?;
        self.lock()
            .providers
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or_else(|| missing("provider"))
    }
    async fn update_provider(&self, _p: &ProviderRecord) -> Result<()> {
        self.check()
    }
    async fn delete_provider(&self, id: &str) -> Result<()> {
        self.check()?;
        self.lock().providers.retain(|p| p.id != id);
        Ok(())
    }
    async fn list_providers(&self) -> Result<Vec<ProviderRecord>> {
        self.check()?;
        Ok(self.lock().providers.clone())
    }
}

#[async_trait]
impl AgentStore for MemStore {
    async fn create_agent(&self, agent: &AgentRecord) -> Result<()> {
        self.check()?;
        self.lock().agents.push(agent.clone());
        Ok(())
    }
    async fn get_agent(&self, id: &str) -> Result<AgentRecord> {
        self.check()?;
        self.lock()
            .agents
            .iter()
            .find(|a| a.id == id)
            .cloned()
            .ok_or_else(|| missing("agent"))
    }
    async fn update_agent(&self, agent: &AgentRecord) -> Result<()> {
        self.check()?;
        let mut st = self.lock();
        if let Some(slot) = st.agents.iter_mut().find(|a| a.id == agent.id) {
            *slot = agent.clone();
        }
        Ok(())
    }
    async fn delete_agent(&self, id: &str) -> Result<()> {
        self.check()?;
        self.lock().agents.retain(|a| a.id != id);
        Ok(())
    }
    async fn list_agents(&self, filter: &AgentFilter) -> Result<Vec<AgentRecord>> {
        self.check()?;
        let mut st = self.lock();
        st.agent_filters.push(filter.clone());
        Ok(st.agents.clone())
    }
}

/// Everything a test may want to configure; defaults give a bare gateway.
#[derive(Default)]
pub struct Options {
    pub brain: Option<Arc<dyn BrainApi>>,
    pub secret_box: Option<Arc<fb_crypto::SecretBox>>,
    pub task_tokens: Option<Arc<dyn TaskTokenResolver>>,
    pub approvals: Option<fb_engine::Approvals>,
    pub dispatcher: Option<Arc<dyn TaskDispatcher>>,
    pub first_password: Option<String>,
    pub dashboard: Option<Dashboard>,
    pub registry: Option<Arc<fb_plugins::Registry>>,
}

/// A response with its body read.
pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn text(&self) -> String {
        String::from_utf8(self.body.clone()).unwrap()
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("not json ({e}): {}", self.text()))
    }

    pub fn error(&self) -> String {
        self.json()["error"].as_str().unwrap_or_default().to_owned()
    }
}

/// A router over a [`MemStore`], with the hub loop running.
pub struct TestApp {
    pub router: Router,
    pub store: Arc<MemStore>,
    pub bus: mpsc::Sender<Event>,
    pub shutdown: CancellationToken,
    pub registry: Arc<fb_plugins::Registry>,
}

impl TestApp {
    pub fn new() -> Self {
        Self::with(Options::default())
    }

    pub fn with(options: Options) -> Self {
        let store = Arc::new(MemStore::default());
        let registry = options.registry.unwrap_or_default();
        let (bus, events) = mpsc::channel(16);
        let server = Server::new(
            "127.0.0.1:0",
            Box::new(events),
            Deps {
                store: store.clone(),
                registry: registry.clone(),
                brain: options.brain,
                secret_box: options.secret_box,
                task_tokens: options.task_tokens,
                approvals: options.approvals,
                dispatcher: options.dispatcher,
                first_password: options.first_password,
                dashboard: options.dashboard,
            },
        );
        let (router, hub_task) = server.into_parts();
        let shutdown = CancellationToken::new();
        tokio::spawn(hub_task.run(shutdown.clone()));
        Self {
            router,
            store,
            bus,
            shutdown,
            registry,
        }
    }

    pub async fn send(&self, request: Request<Body>) -> Reply {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let body = body.collect().await.unwrap().to_bytes().to_vec();
        Reply {
            status: parts.status,
            headers: parts.headers,
            body,
        }
    }

    pub async fn request(
        &self,
        method: Method,
        path: &str,
        auth: Option<&str>,
        body: Option<&str>,
    ) -> Reply {
        let mut builder = Request::builder().method(method).uri(path);
        if let Some(token) = auth {
            builder = builder.header("Authorization", token);
        }
        if body.is_some() {
            builder = builder.header("Content-Type", "application/json");
        }
        let request = builder
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_owned())))
            .unwrap();
        self.send(request).await
    }

    pub async fn get(&self, path: &str) -> Reply {
        self.request(Method::GET, path, None, None).await
    }

    pub async fn post(&self, path: &str, body: &str) -> Reply {
        self.request(Method::POST, path, None, Some(body)).await
    }

    pub async fn put(&self, path: &str, body: &str) -> Reply {
        self.request(Method::PUT, path, None, Some(body)).await
    }

    pub async fn delete(&self, path: &str) -> Reply {
        self.request(Method::DELETE, path, None, None).await
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}
