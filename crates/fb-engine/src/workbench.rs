use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use fb_storage::workbench::{Change, Deletion, Outcome, Session, Start};
use fb_storage::{Loadable, Place, ProjectStore, SkillStore, UnitRuns, UnitStore, loadable};
use fb_workbench::{
    Agent, Checked, Checkout, Connections, Kind, Plan, Purpose, SANDBOX_STOPPED, Sandbox,
    SandboxSpec, State, Step, agent_home, reason,
};
use uuid::Uuid;

use crate::bootlog::BootLog;
use crate::claude::ClaudeConnect;
use crate::skills;

const PORT_POLL: Duration = Duration::from_millis(500);
const NO_PREVIEW: &str = "no preview: ForgeBox found no command and port to run this project; \
     add run and port to .forgebox.yml";

#[derive(Debug, Clone)]
pub struct Settings {
    pub image: String,
    pub agents: Vec<Agent>,
    pub allowed_domains: Vec<String>,
    pub timeouts: Option<Duration>,
}

impl Settings {
    #[must_use]
    pub fn timeout(&self, step: Step) -> Duration {
        self.timeouts.unwrap_or_else(|| step.timeout())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("unit of work not found")]
    NoUnit,
    #[error("unit of work is not on your workbench")]
    NotOnWorkbench,
    #[error("no GitHub connection for {0}: connect GitHub in Settings, under GitHub")]
    NoConnection(Agent),
    #[error("unit of work is not in a factory")]
    NotInFactory,
    #[error("this request has no changes to preview")]
    NoChanges,
    #[error("a session is already active")]
    Active(Box<Session>),
    #[error("workbench: {0}")]
    Store(#[from] fb_storage::Error),
    #[error("workbench: {0}")]
    Backend(#[from] fb_workbench::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum DeleteError {
    #[error("unit of work not found")]
    NoUnit,
    #[error("unit of work is not on your workbench")]
    NotOnWorkbench,
    #[error("the sandbox is still being destroyed")]
    SandboxHeld,
    #[error("workbench: {0}")]
    Store(#[from] fb_storage::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    #[error("workbench: {0}")]
    Store(#[from] fb_storage::Error),
    #[error("workbench: {0}")]
    Backend(#[from] fb_workbench::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum StopError {
    #[error("unit of work not found")]
    NoUnit,
    #[error("no active session")]
    NoActive,
    #[error("workbench: {0}")]
    Store(#[from] fb_storage::Error),
}

pub struct Service {
    pub claude: ClaudeConnect,
    pub workbench: Arc<Workbench>,
    pub terminals: crate::terminals::Terminals,
    pub store: Arc<dyn fb_storage::workbench::Store>,
    pub sandbox: Arc<dyn Sandbox>,
}

impl Service {
    pub async fn open_terminal(
        &self,
        session: &Session,
        kind: Kind,
    ) -> Result<crate::terminals::Info, crate::terminals::AttachError> {
        self.check(session).await?;
        self.terminals.open(session, kind).await
    }

    pub async fn run_command(
        &self,
        session: &Session,
        command: &fb_workbench::Command,
    ) -> Result<crate::terminals::Info, crate::terminals::AttachError> {
        self.check(session).await?;
        self.terminals.run(session, command).await
    }

    async fn check(&self, session: &Session) -> Result<(), crate::terminals::AttachError> {
        use crate::terminals::AttachError;
        match self.workbench.end_if_stopped(session).await {
            Ok(true) => Err(AttachError::NotAvailable),
            Ok(false) => Ok(()),
            Err(CheckError::Store(err)) => Err(AttachError::Store(err)),
            Err(CheckError::Backend(err)) => Err(AttachError::Backend(err)),
        }
    }
}

#[derive(Clone)]
pub struct Records {
    pub units: Arc<dyn UnitStore>,
    pub projects: Arc<dyn ProjectStore>,
    pub skills: Arc<dyn SkillStore>,
    pub runs: Arc<dyn UnitRuns>,
}

pub struct Workbench {
    pub(crate) store: Arc<dyn fb_storage::workbench::Store>,
    pub(crate) units: Arc<dyn UnitStore>,
    pub(crate) projects: Arc<dyn ProjectStore>,
    pub(crate) skills: Arc<dyn SkillStore>,
    pub(crate) runs: Arc<dyn UnitRuns>,
    pub(crate) sandbox: Arc<dyn Sandbox>,
    pub(crate) checkout: Arc<dyn Checkout>,
    pub(crate) connections: Arc<dyn Connections>,
    pub(crate) settings: Settings,
    log: Arc<BootLog>,
}

impl Workbench {
    #[must_use]
    pub fn new(
        store: Arc<dyn fb_storage::workbench::Store>,
        records: Records,
        sandbox: Arc<dyn Sandbox>,
        checkout: Arc<dyn Checkout>,
        connections: Arc<dyn Connections>,
        settings: Settings,
    ) -> Self {
        Self {
            store,
            units: records.units,
            projects: records.projects,
            skills: records.skills,
            runs: records.runs,
            sandbox,
            checkout,
            connections,
            settings,
            log: Arc::new(BootLog::new()),
        }
    }

    #[must_use]
    pub fn log(&self) -> Arc<BootLog> {
        Arc::clone(&self.log)
    }

    pub async fn begin(
        &self,
        unit_id: &str,
        user_id: &str,
        agent: Agent,
    ) -> Result<Session, StartError> {
        let unit = self
            .units
            .get_unit(unit_id)
            .await?
            .filter(|unit| unit.visible_to(user_id))
            .ok_or(StartError::NoUnit)?;
        if !unit.on_workbench_of(user_id) {
            return Err(StartError::NotOnWorkbench);
        }
        if self.connections.token(agent, user_id).await?.is_none() {
            return Err(StartError::NoConnection(agent));
        }
        let new = Session::starting(
            &Uuid::new_v4().to_string(),
            unit_id,
            agent,
            user_id,
            Utc::now(),
        );
        match self.store.start_session(&new).await? {
            Start::Started(session) => Ok(session),
            Start::Active(active) => Err(StartError::Active(Box::new(active))),
            Start::NotOnWorkbench => Err(StartError::NotOnWorkbench),
        }
    }

    pub async fn start(
        self: &Arc<Self>,
        unit_id: &str,
        user_id: &str,
        agent: Agent,
    ) -> Result<Session, StartError> {
        let session = self.begin(unit_id, user_id, agent).await?;
        Ok(self.launch(session))
    }

    pub async fn preview(
        self: &Arc<Self>,
        unit_id: &str,
        user_id: &str,
    ) -> Result<Session, StartError> {
        let session = self.begin_preview(unit_id, user_id).await?;
        Ok(self.launch(session))
    }

    pub async fn begin_preview(&self, unit_id: &str, user_id: &str) -> Result<Session, StartError> {
        let unit = self
            .units
            .get_unit(unit_id)
            .await?
            .filter(|unit| unit.visible_to(user_id))
            .ok_or(StartError::NoUnit)?;
        if unit.place != Place::Factory {
            return Err(StartError::NotInFactory);
        }
        if self.runs.changes_of(unit_id).await?.is_none() {
            return Err(StartError::NoChanges);
        }
        if self
            .connections
            .token(Agent::Claude, user_id)
            .await?
            .is_none()
        {
            return Err(StartError::NoConnection(Agent::Claude));
        }
        let new = Session::previewing(&Uuid::new_v4().to_string(), unit_id, user_id, Utc::now());
        match self.store.start_session(&new).await? {
            Start::Started(session) => Ok(session),
            Start::Active(active) => Err(StartError::Active(Box::new(active))),
            Start::NotOnWorkbench => Err(StartError::NotInFactory),
        }
    }

    fn launch(self: &Arc<Self>, session: Session) -> Session {
        let workbench = Arc::clone(self);
        let to_run = session.clone();
        tokio::spawn(async move {
            workbench.run(to_run).await;
            if let Err(err) = workbench.reconcile().await {
                tracing::warn!(error = %err, "workbench: reconcile failed");
            }
        });
        session
    }

    pub async fn stop(&self, unit_id: &str, user_id: &str) -> Result<Session, StopError> {
        self.units
            .get_unit(unit_id)
            .await?
            .filter(|unit| unit.visible_to(user_id))
            .ok_or(StopError::NoUnit)?;
        let session = self
            .store
            .session_of_unit(unit_id)
            .await?
            .ok_or(StopError::NoActive)?;
        match self
            .store
            .end_session(&session.id, State::Stopped, None, "")
            .await?
        {
            Outcome::Done(stopped) => {
                if let Err(err) = self.reconcile().await {
                    tracing::warn!(error = %err, "workbench: reconcile failed");
                }
                Ok(stopped)
            }
            Outcome::Missing | Outcome::Refused(_) => Err(StopError::NoActive),
        }
    }

    pub async fn delete(
        &self,
        unit_id: &str,
        user_id: &str,
    ) -> Result<Option<Session>, DeleteError> {
        self.units
            .get_unit(unit_id)
            .await?
            .filter(|unit| unit.visible_to(user_id))
            .ok_or(DeleteError::NoUnit)?;
        let stopped = match self.store.session_of_unit(unit_id).await? {
            Some(session) if session.is_active() => {
                match self
                    .store
                    .end_session(&session.id, State::Stopped, None, "")
                    .await?
                {
                    Outcome::Done(stopped) => Some(stopped),
                    Outcome::Missing | Outcome::Refused(_) => None,
                }
            }
            _ => None,
        };
        self.reconcile().await?;
        match self.store.delete_unit(unit_id, user_id).await? {
            Deletion::Deleted => Ok(stopped),
            Deletion::Missing => Err(DeleteError::NoUnit),
            Deletion::NotOnWorkbench => Err(DeleteError::NotOnWorkbench),
            Deletion::SandboxHeld => Err(DeleteError::SandboxHeld),
        }
    }

    pub async fn run(&self, session: Session) {
        let id = session.id.clone();
        match self.pipeline(&session).await {
            Ok(()) => tracing::info!(session = %id, "workbench: session ready"),
            Err(Halt::Stopped) => tracing::info!(session = %id, "workbench: session stopped"),
            Err(Halt::Store(err)) => {
                tracing::error!(session = %id, error = %err, "workbench: store failed");
            }
            Err(Halt::Failed { step, reason }) => {
                tracing::warn!(session = %id, step = %step, reason = %reason, "workbench: step failed");
                self.log.line(&id, &reason, &[]);
                self.log
                    .line(&id, &format!("✗ {} failed", capitalised(step)), &[]);
                if let Err(err) = self
                    .store
                    .end_session(&id, State::Failed, Some(step), &reason)
                    .await
                {
                    tracing::error!(session = %id, error = %err, "workbench: store failed");
                }
            }
        }
    }

    pub async fn end_if_stopped(&self, session: &Session) -> Result<bool, CheckError> {
        if session.state != State::Ready || session.sandbox_id.is_empty() {
            return Ok(false);
        }
        if self.sandbox.running(&session.sandbox_id).await? {
            return Ok(false);
        }
        tracing::warn!(
            session = %session.id,
            sandbox = %session.sandbox_id,
            "workbench: the sandbox stopped, the session ends"
        );
        self.store
            .end_session(&session.id, State::Failed, None, SANDBOX_STOPPED)
            .await?;
        Ok(true)
    }

    pub async fn reconcile(&self) -> fb_storage::Result<usize> {
        for session in self.store.ready_sessions().await? {
            match self.end_if_stopped(&session).await {
                Ok(_) => {}
                Err(CheckError::Store(err)) => return Err(err),
                Err(CheckError::Backend(err)) => tracing::warn!(
                    session = %session.id,
                    error = %err,
                    "workbench: the sandbox could not be checked, the session is kept"
                ),
            }
        }
        let mut destroyed = 0;
        for session in self.store.sessions_to_destroy().await? {
            match self.sandbox.destroy(&session.sandbox_id).await {
                Ok(()) => {
                    self.store.release_sandbox(&session.id).await?;
                    destroyed += 1;
                }
                Err(err) => tracing::warn!(
                    session = %session.id,
                    error = %err,
                    "workbench: sandbox not destroyed"
                ),
            }
        }
        Ok(destroyed)
    }

    async fn pipeline(&self, session: &Session) -> Result<(), Halt> {
        let token = match self
            .connections
            .token(session.agent, &session.created_by)
            .await
        {
            Ok(Some(token)) => token,
            Ok(None) => {
                return Err(Halt::failed(
                    Step::Boot,
                    StartError::NoConnection(session.agent).to_string(),
                    &[],
                ));
            }
            Err(err) => {
                return Err(Halt::failed(
                    Step::Boot,
                    format!("reading the {} connection failed: {err}", session.agent),
                    &[],
                ));
            }
        };
        let secrets = [token.expose()];
        let repository = self.repository_of(session, &secrets).await?;
        let note = |text: &str| self.log.line(&session.id, text, &secrets);

        note(&format!(
            "▸ Boot: creating the sandbox from {}",
            self.settings.image
        ));
        let started = Instant::now();
        let sandbox_id = self.boot(session, &secrets).await?;
        note(&format!("✓ Boot done in {}", took(started)));
        let step = |step| move |err: String| Halt::failed(step, err, &secrets);

        note(&format!("▸ Clone: {repository}"));
        let started = Instant::now();
        let mut checked = self
            .within(Step::Clone, self.checkout.checkout(&repository, &token))
            .await
            .map_err(step(Step::Clone))?;
        note(&checked.log);
        let previewing = session.purpose == Purpose::Preview;
        if previewing {
            let changes = self
                .runs
                .changes_of(&session.unit_id)
                .await
                .map_err(Halt::Store)?
                .ok_or_else(|| step(Step::Clone)(StartError::NoChanges.to_string()))?;
            checked = self
                .within(Step::Clone, self.checkout.apply(checked, &changes))
                .await
                .map_err(step(Step::Clone))?;
            note("Changes of the request applied");
        }
        let plan = Plan::of(&checked.root).map_err(|err| step(Step::Clone)(err.to_string()))?;
        if previewing && plan.preview_port().is_none() {
            return Err(step(Step::Clone)(NO_PREVIEW.to_owned()));
        }
        if !previewing {
            self.load_skills(session, &checked, &secrets).await?;
        }
        self.within(
            Step::Clone,
            self.sandbox.copy_in(&sandbox_id, checked.path()),
        )
        .await
        .map_err(step(Step::Clone))?;
        self.within(Step::Clone, self.sandbox.allow(&sandbox_id, &plan.domains))
            .await
            .map_err(step(Step::Clone))?;
        let mut change = Change::to(State::Installing);
        change.preview_port = plan.preview_port();
        self.advance(session, State::Cloning, &change).await?;
        note(&format!("✓ Clone done in {}", took(started)));

        if let Some(command) = &plan.install {
            note(&format!("▸ Install: {command}"));
            let started = Instant::now();
            let done = self
                .within(Step::Install, self.sandbox.exec(&sandbox_id, command))
                .await
                .map_err(step(Step::Install))?;
            if !done.success {
                return Err(step(Step::Install)(done.output));
            }
            note(&done.output);
            note(&format!("✓ Install done in {}", took(started)));
        }
        self.advance(session, State::Installing, &Change::to(State::Launching))
            .await?;

        if let Some(command) = &plan.run {
            note(&format!("▸ Launch: {command}"));
            let started = Instant::now();
            self.within(Step::Launch, self.sandbox.spawn(&sandbox_id, command))
                .await
                .map_err(step(Step::Launch))?;
            if let Some(port) = plan.preview_port() {
                self.within(Step::Launch, self.wait_for(&sandbox_id, port))
                    .await
                    .map_err(step(Step::Launch))?;
            }
            note(&format!("✓ Launch done in {}", took(started)));
        }
        self.advance(session, State::Launching, &Change::to(State::Ready))
            .await?;
        note("✓ Ready");
        Ok(())
    }

    async fn load_skills(
        &self,
        session: &Session,
        checked: &Checked,
        secrets: &[&str],
    ) -> Result<(), Halt> {
        let fail = |text: String| Halt::failed(Step::Clone, text, secrets);
        let unit = self
            .units
            .get_unit(&session.unit_id)
            .await
            .map_err(Halt::Store)?
            .ok_or_else(|| fail("unit of work not found".into()))?;
        let candidates = self
            .skills
            .list_skills(&unit.project_id, &unit.holder)
            .await
            .map_err(|err| fail(format!("reading the skills failed: {err}")))?;
        let disabled = self
            .skills
            .disabled_skills(&unit.id)
            .await
            .map_err(|err| fail(format!("reading the disabled skills failed: {err}")))?;
        let Loadable { skills, skipped } = loadable(candidates, &disabled);
        let note = |text: &str| self.log.line(&session.id, text, secrets);
        for one in &skipped {
            note(&format!("Skills: {} skipped, {}", one.name, one.reason));
        }
        if skills.is_empty() {
            return Ok(());
        }
        if session.agent != Agent::Claude && !self.settings.agents.contains(&Agent::Claude) {
            note(&format!(
                "Skills: not loaded, {} has no skill folder",
                session.agent
            ));
            return Ok(());
        }
        let done = skills::install(checked.path(), &skills)
            .map_err(|err| fail(format!("loading the skills failed: {err}")))?;
        for one in &done.skipped {
            note(&format!("Skills: {} skipped, {}", one.name, one.reason));
        }
        note(&format!("Skills: loaded {}", done.written.len()));
        Ok(())
    }

    async fn repository_of(&self, session: &Session, secrets: &[&str]) -> Result<String, Halt> {
        let unit = self
            .units
            .get_unit(&session.unit_id)
            .await
            .map_err(Halt::Store)?
            .ok_or_else(|| Halt::failed(Step::Boot, "unit of work not found".into(), secrets))?;
        let project = self
            .projects
            .get_project(&unit.project_id)
            .await
            .map_err(Halt::Store)?
            .ok_or_else(|| Halt::failed(Step::Boot, "project not found".into(), secrets))?;
        Ok(project.repository)
    }

    async fn boot(&self, session: &Session, secrets: &[&str]) -> Result<String, Halt> {
        let mut agents = Vec::new();
        if session.purpose == Purpose::Work {
            agents.push(session.agent);
            for agent in &self.settings.agents {
                if !agents.contains(agent) {
                    agents.push(*agent);
                }
            }
        }
        let domains = agents
            .iter()
            .flat_map(|agent| agent.domains())
            .map(|domain| (*domain).to_owned())
            .chain(self.settings.allowed_domains.iter().cloned())
            .collect();
        let agent_homes = agents
            .iter()
            .filter_map(|agent| agent_home(*agent, &session.created_by))
            .collect();
        let spec = SandboxSpec {
            image: self.settings.image.clone(),
            domains,
            agent_homes,
        };
        let sandbox_id = self
            .within(Step::Boot, self.sandbox.create(&spec))
            .await
            .map_err(|err| Halt::failed(Step::Boot, err, secrets))?;
        let mut change = Change::to(State::Cloning);
        change.sandbox_id = Some(sandbox_id.clone());
        match self
            .store
            .advance_session(&session.id, State::Starting, &change)
            .await
        {
            Ok(Outcome::Done(_)) => Ok(sandbox_id),
            Ok(Outcome::Missing | Outcome::Refused(_)) => {
                self.discard(&sandbox_id).await;
                Err(Halt::Stopped)
            }
            Err(err) => {
                self.discard(&sandbox_id).await;
                Err(Halt::Store(err))
            }
        }
    }

    async fn advance(&self, session: &Session, from: State, change: &Change) -> Result<(), Halt> {
        match self
            .store
            .advance_session(&session.id, from, change)
            .await
            .map_err(Halt::Store)?
        {
            Outcome::Done(_) => Ok(()),
            Outcome::Missing | Outcome::Refused(_) => Err(Halt::Stopped),
        }
    }

    async fn discard(&self, sandbox_id: &str) {
        if let Err(err) = self.sandbox.destroy(sandbox_id).await {
            tracing::warn!(sandbox = %sandbox_id, error = %err, "workbench: sandbox not destroyed");
        }
    }

    async fn within<T>(
        &self,
        step: Step,
        work: impl Future<Output = Result<T, fb_workbench::Error>>,
    ) -> Result<T, String> {
        match tokio::time::timeout(self.settings.timeout(step), work).await {
            Ok(done) => done.map_err(|err| err.to_string()),
            Err(_) => Err("timeout".to_owned()),
        }
    }

    async fn wait_for(&self, sandbox_id: &str, port: u16) -> Result<(), fb_workbench::Error> {
        while !self.sandbox.port_open(sandbox_id, port).await? {
            tokio::time::sleep(PORT_POLL).await;
        }
        Ok(())
    }
}

enum Halt {
    Failed { step: Step, reason: String },
    Stopped,
    Store(fb_storage::Error),
}

impl Halt {
    fn failed(step: Step, text: String, secrets: &[&str]) -> Self {
        Halt::Failed {
            step,
            reason: reason(&text, secrets),
        }
    }
}

fn took(since: Instant) -> String {
    format!("{:.1}s", since.elapsed().as_secs_f32())
}

fn capitalised(step: Step) -> String {
    let name = step.to_string();
    let mut chars = name.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::net::SocketAddr;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use chrono::{DateTime, Utc};
    use fb_storage::workbench::{Change, Deletion, Outcome, Start, Store};
    use fb_storage::{
        MockProjectStore, MockSkillStore, MockUnitRuns, MockUnitStore, Place, Project, Scope,
        Skill, Unit,
    };
    use fb_workbench::{
        Error as WbError, Exec, Kind, MockCheckout, MockConnections, MockSandbox, Root, State,
        Token,
    };
    use mockall::predicate::eq;
    use tempfile::tempdir;

    use super::*;
    use crate::terminals::{AttachError, Terminals};

    fn at() -> DateTime<Utc> {
        DateTime::<Utc>::from_timestamp(1_700_000_000, 0).unwrap()
    }

    #[derive(Default)]
    struct FakeStore {
        sessions: Mutex<HashMap<String, Session>>,
        released: Mutex<Vec<String>>,
        deleted: Mutex<Vec<()>>,
        fail_listing: std::sync::atomic::AtomicBool,
    }

    impl FakeStore {
        fn with(session: &Session) -> Self {
            let store = Self::default();
            store
                .sessions
                .lock()
                .unwrap()
                .insert(session.id.clone(), session.clone());
            store
        }

        fn get(&self, id: &str) -> Session {
            self.sessions.lock().unwrap().get(id).cloned().unwrap()
        }

        fn stop(&self, id: &str) {
            let mut sessions = self.sessions.lock().unwrap();
            let session = sessions.get_mut(id).unwrap();
            session.state = State::Stopped;
            session.step = None;
            session.ended_at = Some(at());
        }
    }

    #[async_trait]
    impl Store for FakeStore {
        async fn start_session(&self, new: &Session) -> fb_storage::Result<Start> {
            let mut sessions = self.sessions.lock().unwrap();
            if let Some(active) = sessions
                .values()
                .find(|s| s.unit_id == new.unit_id && s.is_active())
            {
                return Ok(Start::Active(active.clone()));
            }
            sessions.insert(new.id.clone(), new.clone());
            Ok(Start::Started(new.clone()))
        }

        async fn get_session(&self, id: &str) -> fb_storage::Result<Option<Session>> {
            Ok(self.sessions.lock().unwrap().get(id).cloned())
        }

        async fn session_of_unit(&self, unit_id: &str) -> fb_storage::Result<Option<Session>> {
            Ok(self
                .sessions
                .lock()
                .unwrap()
                .values()
                .filter(|s| s.unit_id == unit_id)
                .max_by_key(|s| (s.is_active(), s.created_at))
                .cloned())
        }

        async fn advance_session(
            &self,
            id: &str,
            from: State,
            change: &Change,
        ) -> fb_storage::Result<Outcome> {
            let mut sessions = self.sessions.lock().unwrap();
            let Some(session) = sessions.get_mut(id) else {
                return Ok(Outcome::Missing);
            };
            if session.state != from {
                return Ok(Outcome::Refused(session.clone()));
            }
            session.state = change.state;
            session.step = change.step;
            session.reason = change.reason.clone();
            if let Some(sandbox_id) = &change.sandbox_id {
                session.sandbox_id = sandbox_id.clone();
            }
            if change.preview_port.is_some() {
                session.preview_port = change.preview_port;
            }
            Ok(Outcome::Done(session.clone()))
        }

        async fn end_session(
            &self,
            id: &str,
            state: State,
            step: Option<Step>,
            reason: &str,
        ) -> fb_storage::Result<Outcome> {
            let mut sessions = self.sessions.lock().unwrap();
            let Some(session) = sessions.get_mut(id) else {
                return Ok(Outcome::Missing);
            };
            if !session.is_active() {
                return Ok(Outcome::Refused(session.clone()));
            }
            session.state = state;
            session.step = step;
            session.reason = reason.to_owned();
            session.ended_at = Some(at());
            Ok(Outcome::Done(session.clone()))
        }

        async fn release_sandbox(&self, id: &str) -> fb_storage::Result<Outcome> {
            let mut sessions = self.sessions.lock().unwrap();
            let Some(session) = sessions.get_mut(id) else {
                return Ok(Outcome::Missing);
            };
            session.sandbox_id.clear();
            self.released.lock().unwrap().push(id.to_owned());
            Ok(Outcome::Done(session.clone()))
        }

        async fn delete_unit(
            &self,
            _unit_id: &str,
            _user_id: &str,
        ) -> fb_storage::Result<Deletion> {
            let mut sessions = self.sessions.lock().unwrap();
            if sessions.values().any(|s| !s.sandbox_id.is_empty()) {
                return Ok(Deletion::SandboxHeld);
            }
            sessions.clear();
            self.deleted.lock().unwrap().push(());
            Ok(Deletion::Deleted)
        }

        async fn ready_sessions(&self) -> fb_storage::Result<Vec<Session>> {
            Ok(self
                .sessions
                .lock()
                .unwrap()
                .values()
                .filter(|s| s.state == State::Ready && !s.sandbox_id.is_empty())
                .cloned()
                .collect())
        }

        async fn sessions_to_destroy(&self) -> fb_storage::Result<Vec<Session>> {
            if self.fail_listing.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(fb_storage::Error::NotFound("workbench sandboxes"));
            }
            Ok(self
                .sessions
                .lock()
                .unwrap()
                .values()
                .filter(|s| !s.is_active() && !s.sandbox_id.is_empty())
                .cloned()
                .collect())
        }
    }

    fn settings() -> Settings {
        Settings {
            image: "forgebox/workbench:test".into(),
            agents: vec![Agent::Copilot],
            allowed_domains: vec!["ops.example".into()],
            timeouts: Some(Duration::from_secs(5)),
        }
    }

    fn new_session() -> Session {
        Session::starting("s1", "u1", Agent::Copilot, "ana", at())
    }

    fn project() -> Project {
        Project {
            id: "p1".into(),
            name: "shop".into(),
            repository: "https://git.example.com/acme/shop.git".into(),
            created_by: "ana".into(),
            created_at: at(),
            updated_at: at(),
        }
    }

    fn unit(place: Place, holder: &str) -> Unit {
        Unit {
            id: "u1".into(),
            project_id: "p1".into(),
            title: "Fix".into(),
            request: String::new(),
            branch: String::new(),
            place,
            holder: holder.into(),
            factory_id: String::new(),
            line_id: String::new(),
            node_id: String::new(),
            state: None,
            reason: String::new(),
            created_by: "ana".into(),
            created_at: at(),
            updated_at: at(),
        }
    }

    fn units_returning(unit: Option<Unit>) -> MockUnitStore {
        let mut units = MockUnitStore::new();
        units.expect_get_unit().returning(move |_| Ok(unit.clone()));
        units
    }

    fn projects() -> MockProjectStore {
        let mut projects = MockProjectStore::new();
        projects
            .expect_get_project()
            .returning(|_| Ok(Some(project())));
        projects
    }

    fn no_skills() -> MockSkillStore {
        let mut skills = MockSkillStore::new();
        skills.expect_list_skills().returning(|_, _| Ok(Vec::new()));
        skills
            .expect_disabled_skills()
            .returning(|_| Ok(Vec::new()));
        skills
    }

    fn a_skill(name: &str, scope: Scope, owner: &str) -> Skill {
        Skill {
            id: format!("id-{name}-{owner}"),
            project_id: "p1".into(),
            name: name.into(),
            description: format!("when to use {name}"),
            instructions: format!("how to {name}"),
            scope,
            owner: owner.into(),
            created_by: "ana".into(),
            created_at: at(),
            updated_at: at(),
        }
    }

    fn skills_of(listed: Vec<Skill>, disabled: Vec<String>) -> MockSkillStore {
        let mut skills = MockSkillStore::new();
        skills
            .expect_list_skills()
            .withf(|project, user| project == "p1" && user == "ana")
            .returning(move |_, _| Ok(listed.clone()));
        skills
            .expect_disabled_skills()
            .withf(|unit| unit == "u1")
            .returning(move |_| Ok(disabled.clone()));
        skills
    }

    fn bench_with_skills(
        store: Arc<FakeStore>,
        sandbox: MockSandbox,
        checkout: MockCheckout,
        skills: MockSkillStore,
    ) -> Workbench {
        Workbench::new(
            store,
            Records {
                units: Arc::new(units_returning(Some(unit(Place::Workbench, "ana")))),
                projects: Arc::new(projects()),
                skills: Arc::new(skills),
                runs: Arc::new(MockUnitRuns::new()),
            },
            Arc::new(sandbox),
            Arc::new(checkout),
            Arc::new(connected()),
            settings(),
        )
    }

    fn connected() -> MockConnections {
        let mut connections = MockConnections::new();
        connections
            .expect_token()
            .returning(|_, _| Ok(Some(Token::new("gho_secret"))));
        connections
    }

    fn checked(files: &[&str], package_json: Option<&str>) -> Checked {
        Checked::new(
            tempdir().unwrap(),
            Root {
                files: files.iter().map(|f| (*f).to_string()).collect(),
                package_json: package_json.map(str::to_string),
                forgebox_yml: None,
                apps: Vec::new(),
            },
        )
    }

    fn checkout_of(checked: Checked) -> MockCheckout {
        let mut checkout = MockCheckout::new();
        let checked = Mutex::new(Some(checked));
        checkout
            .expect_checkout()
            .withf(|repository, token| {
                repository == "https://git.example.com/acme/shop.git"
                    && token.expose() == "gho_secret"
            })
            .returning(move |_, _| Ok(checked.lock().unwrap().take().unwrap()));
        checkout
    }

    fn bench(
        store: Arc<FakeStore>,
        sandbox: MockSandbox,
        checkout: MockCheckout,
        connections: MockConnections,
    ) -> Workbench {
        Workbench::new(
            store,
            Records {
                units: Arc::new(units_returning(Some(unit(Place::Workbench, "ana")))),
                projects: Arc::new(projects()),
                skills: Arc::new(no_skills()),
                runs: Arc::new(MockUnitRuns::new()),
            },
            Arc::new(sandbox),
            Arc::new(checkout),
            Arc::new(connections),
            settings(),
        )
    }

    const DEV: &str = r#"{"scripts":{"dev":"vite"}}"#;

    fn a_sandbox_for_any_agent() -> MockSandbox {
        let mut sandbox = MockSandbox::new();
        sandbox.expect_create().returning(|_| Ok("box-1".into()));
        sandbox
    }

    fn a_booting_sandbox() -> MockSandbox {
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_create()
            .withf(|spec| {
                spec.image == "forgebox/workbench:test"
                    && spec.domains
                        == [
                            "api.github.com",
                            "api.githubcopilot.com",
                            "github.com",
                            "ops.example",
                        ]
            })
            .returning(|_| Ok("box-1".into()));
        sandbox
    }

    #[tokio::test]
    async fn the_sandbox_allows_every_declared_agent_and_mounts_the_sign_in_of_the_person() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_create()
            .withf(|spec| {
                let claude = spec.domains.iter().any(|d| d == "claude.ai");
                let copilot = spec.domains.iter().any(|d| d == "api.githubcopilot.com");
                let homes: Vec<_> = spec.agent_homes.iter().map(|h| h.path.as_str()).collect();
                claude && copilot && homes == ["/home/forge/.claude"]
            })
            .returning(|_| Err(WbError::Backend("stop here".into())));
        let mut bench = bench(store.clone(), sandbox, MockCheckout::new(), connected());
        bench.settings.agents = vec![Agent::Copilot, Agent::Claude];

        bench.run(session).await;

        assert_eq!(store.get("s1").reason, "stop here");
    }

    #[tokio::test]
    async fn a_node_project_reaches_ready_with_its_preview() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let mut sandbox = a_booting_sandbox();
        sandbox.expect_copy_in().times(1).returning(|_, _| Ok(()));
        sandbox
            .expect_allow()
            .with(eq("box-1"), eq(vec!["registry.npmjs.org".to_string()]))
            .times(1)
            .returning(|_, _| Ok(()));
        sandbox
            .expect_exec()
            .with(eq("box-1"), eq("npm ci"))
            .times(1)
            .returning(|_, _| {
                Ok(Exec {
                    success: true,
                    output: String::new(),
                })
            });
        sandbox
            .expect_spawn()
            .with(eq("box-1"), eq("npm run dev"))
            .times(1)
            .returning(|_, _| Ok(()));
        sandbox
            .expect_port_open()
            .with(eq("box-1"), eq(3000))
            .returning(|_, _| Ok(true));
        let checkout = checkout_of(checked(&["package.json", "package-lock.json"], Some(DEV)));
        let bench = bench(store.clone(), sandbox, checkout, connected());

        bench.run(session).await;

        let got = store.get("s1");
        assert_eq!(got.state, State::Ready);
        assert_eq!(got.step, None);
        assert_eq!(got.sandbox_id, "box-1");
        assert_eq!(got.preview_port, Some(3000));
        assert_eq!(got.reason, "");
    }

    #[tokio::test]
    async fn a_session_logs_every_step_and_the_output_of_the_install() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let mut sandbox = a_booting_sandbox();
        sandbox.expect_copy_in().returning(|_, _| Ok(()));
        sandbox.expect_allow().returning(|_, _| Ok(()));
        sandbox.expect_exec().returning(|_, _| {
            Ok(Exec {
                success: true,
                output: "added 120 packages\ntoken gho_secret".into(),
            })
        });
        sandbox.expect_spawn().returning(|_, _| Ok(()));
        sandbox.expect_port_open().returning(|_, _| Ok(true));
        let mut checked = checked(&["package.json", "package-lock.json"], Some(DEV));
        checked.log = "Cloning into 'x'...\nReceiving objects: 100%".into();
        let bench = bench(store, sandbox, checkout_of(checked), connected());

        bench.run(session).await;

        let log = bench.log().read("s1");
        for expected in [
            "▸ Boot: creating the sandbox from forgebox/workbench:test",
            "✓ Boot done in ",
            "▸ Clone: https://git.example.com/acme/shop.git",
            "Receiving objects: 100%",
            "✓ Clone done in ",
            "▸ Install: npm ci",
            "added 120 packages",
            "✓ Install done in ",
            "▸ Launch: npm run dev",
            "✓ Launch done in ",
            "✓ Ready",
        ] {
            assert!(log.contains(expected), "{expected:?} in {log}");
        }
        assert!(!log.contains("gho_secret"), "{log}");
    }

    #[tokio::test]
    async fn a_failed_step_ends_the_log_with_its_failure() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let mut sandbox = a_booting_sandbox();
        sandbox.expect_copy_in().returning(|_, _| Ok(()));
        sandbox.expect_allow().returning(|_, _| Ok(()));
        sandbox.expect_exec().returning(|_, _| {
            Ok(Exec {
                success: false,
                output: "npm ERR! not found".into(),
            })
        });
        let checkout = checkout_of(checked(&["package.json"], Some(DEV)));
        let bench = bench(store, sandbox, checkout, connected());

        bench.run(session).await;

        let log = bench.log().read("s1");
        assert!(log.contains("npm ERR! not found"), "{log}");
        assert!(log.ends_with("✗ Install failed\n"), "{log}");
    }

    #[tokio::test]
    async fn a_project_with_nothing_to_install_or_run_is_ready_without_preview() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let mut sandbox = a_booting_sandbox();
        sandbox.expect_copy_in().returning(|_, _| Ok(()));
        sandbox
            .expect_allow()
            .with(eq("box-1"), eq(Vec::<String>::new()))
            .returning(|_, _| Ok(()));
        let checkout = checkout_of(checked(&["README.md"], None));
        let bench = bench(store.clone(), sandbox, checkout, connected());

        bench.run(session).await;

        let got = store.get("s1");
        assert_eq!(got.state, State::Ready);
        assert_eq!(got.preview_port, None);
    }

    #[tokio::test]
    async fn a_boot_failure_fails_the_session_at_boot() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_create()
            .returning(|_| Err(WbError::Backend("no capacity".into())));
        let bench = bench(store.clone(), sandbox, MockCheckout::new(), connected());

        bench.run(session).await;

        let got = store.get("s1");
        assert_eq!(got.state, State::Failed);
        assert_eq!(got.step, Some(Step::Boot));
        assert_eq!(got.reason, "no capacity");
        assert_eq!(got.sandbox_id, "");
    }

    #[tokio::test]
    async fn a_missing_connection_fails_at_boot_before_any_sandbox() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let mut connections = MockConnections::new();
        connections.expect_token().returning(|_, _| Ok(None));
        let bench = bench(
            store.clone(),
            MockSandbox::new(),
            MockCheckout::new(),
            connections,
        );

        bench.run(session).await;

        let got = store.get("s1");
        assert_eq!(got.state, State::Failed);
        assert_eq!(got.step, Some(Step::Boot));
        assert_eq!(
            got.reason,
            "no GitHub connection for copilot: connect GitHub in Settings, under GitHub"
        );
    }

    #[rstest::rstest]
    #[case::no_connection(
        None,
        "no GitHub connection for copilot: connect GitHub in Settings, under GitHub"
    )]
    #[case::unreadable_connection(
        Some("keychain locked"),
        "reading the copilot connection failed: keychain locked"
    )]
    #[tokio::test]
    async fn a_connection_that_cannot_be_used_fails_at_boot_with_its_cause(
        #[case] failure: Option<&'static str>,
        #[case] reason: &str,
    ) {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let mut connections = MockConnections::new();
        connections
            .expect_token()
            .returning(move |_, _| match failure {
                None => Ok(None),
                Some(text) => Err(WbError::Backend(text.to_owned())),
            });
        let bench = bench(
            store.clone(),
            MockSandbox::new(),
            MockCheckout::new(),
            connections,
        );

        bench.run(session).await;

        let got = store.get("s1");
        assert_eq!(got.state, State::Failed);
        assert_eq!(got.step, Some(Step::Boot));
        assert_eq!(got.reason, reason);
        assert_eq!(got.sandbox_id, "");
    }

    #[tokio::test]
    async fn a_clone_failure_fails_at_clone_and_never_shows_the_token() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let sandbox = a_booting_sandbox();
        let mut checkout = MockCheckout::new();
        checkout.expect_checkout().returning(|_, _| {
            Err(WbError::Backend(
                "fatal: could not read from https://gho_secret@git.example.com".into(),
            ))
        });
        let bench = bench(store.clone(), sandbox, checkout, connected());

        bench.run(session).await;

        let got = store.get("s1");
        assert_eq!(got.state, State::Failed);
        assert_eq!(got.step, Some(Step::Clone));
        assert!(!got.reason.contains("gho_secret"), "{}", got.reason);
        assert!(got.reason.contains("fatal"));
        assert_eq!(got.sandbox_id, "box-1");
    }

    #[tokio::test]
    async fn an_invalid_forgebox_yml_fails_at_clone() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let sandbox = a_booting_sandbox();
        let mut broken = checked(&["package.json"], Some(DEV));
        broken.root.forgebox_yml = Some("port: 0".into());
        let bench = bench(store.clone(), sandbox, checkout_of(broken), connected());

        bench.run(session).await;

        let got = store.get("s1");
        assert_eq!(got.state, State::Failed);
        assert_eq!(got.step, Some(Step::Clone));
        assert!(
            got.reason.starts_with("invalid .forgebox.yml:"),
            "{}",
            got.reason
        );
    }

    #[tokio::test]
    async fn a_failed_install_keeps_the_last_lines_without_secrets() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let mut sandbox = a_booting_sandbox();
        sandbox.expect_copy_in().returning(|_, _| Ok(()));
        sandbox.expect_allow().returning(|_, _| Ok(()));
        sandbox.expect_exec().returning(|_, _| {
            Ok(Exec {
                success: false,
                output: "npm ERR! 404 gho_secret\nnpm ERR! not found".into(),
            })
        });
        let checkout = checkout_of(checked(&["package.json"], Some(DEV)));
        let bench = bench(store.clone(), sandbox, checkout, connected());

        bench.run(session).await;

        let got = store.get("s1");
        assert_eq!(got.state, State::Failed);
        assert_eq!(got.step, Some(Step::Install));
        assert_eq!(got.reason, "npm ERR! 404 ***\nnpm ERR! not found");
    }

    struct Hanging;

    #[async_trait]
    impl Sandbox for Hanging {
        async fn create(&self, _: &fb_workbench::SandboxSpec) -> Result<String, WbError> {
            Ok("box-1".into())
        }
        async fn allow(&self, _: &str, _: &[String]) -> Result<(), WbError> {
            Ok(())
        }
        async fn copy_in(&self, _: &str, _: &std::path::Path) -> Result<(), WbError> {
            Ok(())
        }
        async fn exec(&self, _: &str, _: &str) -> Result<Exec, WbError> {
            std::future::pending().await
        }
        async fn spawn(&self, _: &str, _: &str) -> Result<(), WbError> {
            Ok(())
        }
        async fn stream(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: &[(String, String)],
        ) -> Result<Box<dyn fb_workbench::Lines>, WbError> {
            Err(WbError::Backend("unused".into()))
        }
        async fn port_open(&self, _: &str, _: u16) -> Result<bool, WbError> {
            Ok(false)
        }
        async fn address(&self, _: &str, _: u16) -> Result<SocketAddr, WbError> {
            Err(WbError::Backend("unused".into()))
        }
        async fn open_terminal(
            &self,
            _: &str,
            _: &str,
            _: &[(String, String)],
            _: fb_workbench::TerminalSize,
        ) -> Result<Box<dyn fb_workbench::Terminal>, WbError> {
            Err(WbError::Backend("unused".into()))
        }
        async fn running(&self, _: &str) -> Result<bool, WbError> {
            Ok(true)
        }
        async fn pause(&self, _: &str) -> Result<(), WbError> {
            Ok(())
        }
        async fn resume(&self, _: &str) -> Result<(), WbError> {
            Ok(())
        }
        async fn destroy(&self, _: &str) -> Result<(), WbError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn the_skills_of_the_worker_are_in_the_working_copy_before_it_is_copied() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let mut sandbox = a_sandbox_for_any_agent();
        sandbox.expect_copy_in().times(1).returning(|_, from| {
            let skill = std::fs::read_to_string(from.join(".claude/skills/review/SKILL.md"))
                .map_err(|err| WbError::Backend(err.to_string()))?;
            assert!(skill.contains("name: review"), "{skill}");
            assert!(from.join(".claude/skills/mine/SKILL.md").is_file());
            assert!(!from.join(".claude/skills/off").exists());
            Ok(())
        });
        sandbox.expect_allow().returning(|_, _| Ok(()));
        let skills = skills_of(
            vec![
                a_skill("review", Scope::Project, ""),
                a_skill("mine", Scope::Personal, "ana"),
                a_skill("off", Scope::Project, ""),
            ],
            vec![a_skill("off", Scope::Project, "").id],
        );
        let mut bench = bench_with_skills(
            store.clone(),
            sandbox,
            checkout_of(checked(&[], None)),
            skills,
        );
        bench.settings.agents = vec![Agent::Copilot, Agent::Claude];

        bench.run(session).await;

        let log = bench.log().read("s1");
        assert_eq!(store.get("s1").state, State::Ready, "{log}");
        assert!(log.contains("Skills: loaded 2"), "{log}");
    }

    #[tokio::test]
    async fn a_personal_skill_that_a_project_skill_shadows_is_reported_not_loaded() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let mut sandbox = a_sandbox_for_any_agent();
        sandbox.expect_copy_in().returning(|_, from| {
            let text = std::fs::read_to_string(from.join(".claude/skills/review/SKILL.md"))
                .map_err(|err| WbError::Backend(err.to_string()))?;
            assert!(text.contains("how to review"));
            Ok(())
        });
        sandbox.expect_allow().returning(|_, _| Ok(()));
        let skills = skills_of(
            vec![
                a_skill("review", Scope::Project, ""),
                a_skill("review", Scope::Personal, "ana"),
            ],
            vec![],
        );
        let mut bench = bench_with_skills(store, sandbox, checkout_of(checked(&[], None)), skills);
        bench.settings.agents = vec![Agent::Claude];

        bench.run(session).await;

        let log = bench.log().read("s1");
        assert!(
            log.contains("Skills: review skipped, a project skill has the same name"),
            "{log}"
        );
        assert!(log.contains("Skills: loaded 1"), "{log}");
    }

    #[tokio::test]
    async fn an_agent_without_a_skill_folder_gets_nothing_and_the_log_says_so() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let mut sandbox = a_booting_sandbox();
        sandbox.expect_copy_in().returning(|_, from| {
            assert!(!from.join(".claude").exists());
            Ok(())
        });
        sandbox.expect_allow().returning(|_, _| Ok(()));
        let skills = skills_of(vec![a_skill("review", Scope::Project, "")], vec![]);
        let bench = bench_with_skills(store, sandbox, checkout_of(checked(&[], None)), skills);

        bench.run(session).await;

        let log = bench.log().read("s1");
        assert!(
            log.contains("Skills: not loaded, copilot has no skill folder"),
            "{log}"
        );
    }

    #[tokio::test]
    async fn no_skill_means_no_skill_line_in_the_log() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let mut sandbox = a_sandbox_for_any_agent();
        sandbox.expect_copy_in().returning(|_, _| Ok(()));
        sandbox.expect_allow().returning(|_, _| Ok(()));
        let mut bench = bench_with_skills(
            store,
            sandbox,
            checkout_of(checked(&[], None)),
            skills_of(vec![], vec![]),
        );
        bench.settings.agents = vec![Agent::Claude];

        bench.run(session).await;

        assert!(!bench.log().read("s1").contains("Skills"));
    }

    #[tokio::test]
    async fn a_failure_to_read_the_skills_fails_the_clone_step_with_its_cause() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let sandbox = a_booting_sandbox();
        let mut skills = MockSkillStore::new();
        skills
            .expect_list_skills()
            .returning(|_, _| Err(fb_storage::Error::NotFound("skills")));
        let bench = bench_with_skills(
            store.clone(),
            sandbox,
            checkout_of(checked(&[], None)),
            skills,
        );

        bench.run(session).await;

        let got = store.get("s1");
        assert_eq!(got.state, State::Failed);
        assert_eq!(got.step, Some(Step::Clone));
        assert!(
            got.reason
                .contains("reading the skills failed: skills: not found"),
            "{}",
            got.reason
        );
    }

    #[tokio::test]
    async fn a_skill_folder_that_cannot_be_written_fails_the_clone_step() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let sandbox = a_sandbox_for_any_agent();
        let checked = checked(&[], None);
        std::fs::write(checked.path().join(".claude"), "a file").unwrap();
        let skills = skills_of(vec![a_skill("review", Scope::Project, "")], vec![]);
        let mut bench = bench_with_skills(store.clone(), sandbox, checkout_of(checked), skills);
        bench.settings.agents = vec![Agent::Claude];

        bench.run(session).await;

        let got = store.get("s1");
        assert_eq!(got.state, State::Failed);
        assert_eq!(got.step, Some(Step::Clone));
        assert!(
            got.reason.contains("loading the skills failed"),
            "{}",
            got.reason
        );
    }

    #[tokio::test(start_paused = true)]
    async fn an_install_that_never_ends_times_out() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let checkout = checkout_of(checked(&["package.json"], Some(DEV)));
        let bench = Workbench::new(
            store.clone(),
            Records {
                units: Arc::new(units_returning(Some(unit(Place::Workbench, "ana")))),
                projects: Arc::new(projects()),
                skills: Arc::new(no_skills()),
                runs: Arc::new(MockUnitRuns::new()),
            },
            Arc::new(Hanging),
            Arc::new(checkout),
            Arc::new(connected()),
            settings(),
        );

        bench.run(session).await;

        let got = store.get("s1");
        assert_eq!(got.state, State::Failed);
        assert_eq!(got.step, Some(Step::Install));
        assert_eq!(got.reason, "timeout");
    }

    #[tokio::test(start_paused = true)]
    async fn a_port_that_never_opens_times_out_at_launch() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        let mut sandbox = a_booting_sandbox();
        sandbox.expect_copy_in().returning(|_, _| Ok(()));
        sandbox.expect_allow().returning(|_, _| Ok(()));
        sandbox.expect_exec().returning(|_, _| {
            Ok(Exec {
                success: true,
                output: String::new(),
            })
        });
        sandbox.expect_spawn().returning(|_, _| Ok(()));
        sandbox.expect_port_open().returning(|_, _| Ok(false));
        let checkout = checkout_of(checked(&["package.json"], Some(DEV)));
        let bench = bench(store.clone(), sandbox, checkout, connected());

        bench.run(session).await;

        let got = store.get("s1");
        assert_eq!(got.state, State::Failed);
        assert_eq!(got.step, Some(Step::Launch));
        assert_eq!(got.reason, "timeout");
    }

    #[tokio::test]
    async fn a_session_stopped_during_boot_has_its_new_sandbox_destroyed_at_once() {
        let session = new_session();
        let store = Arc::new(FakeStore::with(&session));
        store.stop("s1");
        let mut sandbox = a_booting_sandbox();
        sandbox
            .expect_destroy()
            .with(eq("box-1"))
            .times(1)
            .returning(|_| Ok(()));
        let bench = bench(store.clone(), sandbox, MockCheckout::new(), connected());

        bench.run(session).await;

        assert_eq!(store.get("s1").state, State::Stopped);
    }

    #[tokio::test]
    async fn begin_creates_a_starting_session() {
        let store = Arc::new(FakeStore::default());
        let bench = bench(
            store.clone(),
            MockSandbox::new(),
            MockCheckout::new(),
            connected(),
        );

        let session = bench.begin("u1", "ana", Agent::Copilot).await.unwrap();

        assert_eq!(session.state, State::Starting);
        assert_eq!(session.unit_id, "u1");
        assert_eq!(session.created_by, "ana");
        assert_eq!(store.get(&session.id), session);
    }

    #[tokio::test]
    async fn begin_follows_the_check_order_of_the_spec() {
        let bench_with = |unit: Option<Unit>, connections: MockConnections, store: FakeStore| {
            Workbench::new(
                Arc::new(store),
                Records {
                    units: Arc::new(units_returning(unit)),
                    projects: Arc::new(projects()),
                    skills: Arc::new(no_skills()),
                    runs: Arc::new(MockUnitRuns::new()),
                },
                Arc::new(MockSandbox::new()),
                Arc::new(MockCheckout::new()),
                Arc::new(connections),
                settings(),
            )
        };
        let none = || {
            let mut c = MockConnections::new();
            c.expect_token().returning(|_, _| Ok(None));
            c
        };

        let missing = bench_with(None, connected(), FakeStore::default());
        assert!(matches!(
            missing.begin("u1", "ana", Agent::Copilot).await,
            Err(StartError::NoUnit)
        ));

        let theirs = bench_with(
            Some(unit(Place::Workbench, "bob")),
            connected(),
            FakeStore::default(),
        );
        assert!(matches!(
            theirs.begin("u1", "ana", Agent::Copilot).await,
            Err(StartError::NoUnit)
        ));

        let in_factory = bench_with(
            Some(unit(Place::Factory, "")),
            connected(),
            FakeStore::default(),
        );
        assert!(matches!(
            in_factory.begin("u1", "ana", Agent::Copilot).await,
            Err(StartError::NotOnWorkbench)
        ));

        let unconnected = bench_with(
            Some(unit(Place::Workbench, "ana")),
            none(),
            FakeStore::with(&new_session()),
        );
        assert!(matches!(
            unconnected.begin("u1", "ana", Agent::Copilot).await,
            Err(StartError::NoConnection(Agent::Copilot))
        ));

        let active = bench_with(
            Some(unit(Place::Workbench, "ana")),
            connected(),
            FakeStore::with(&new_session()),
        );
        assert!(matches!(
            active.begin("u1", "ana", Agent::Copilot).await,
            Err(StartError::Active(found)) if found.id == "s1"
        ));
    }

    #[tokio::test]
    async fn stop_ends_the_active_session_and_destroys_its_sandbox() {
        let mut running = new_session();
        running.state = State::Cloning;
        running.step = Some(Step::Clone);
        running.sandbox_id = "box-1".into();
        let store = Arc::new(FakeStore::with(&running));
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_destroy()
            .with(eq("box-1"))
            .times(1)
            .returning(|_| Ok(()));
        let bench = bench(store.clone(), sandbox, MockCheckout::new(), connected());

        let stopped = bench.stop("u1", "ana").await.unwrap();

        assert_eq!(stopped.state, State::Stopped);
        assert_eq!(store.get("s1").sandbox_id, "");
        assert_eq!(*store.released.lock().unwrap(), vec!["s1".to_string()]);
    }

    #[tokio::test]
    async fn delete_stops_the_session_destroys_its_sandbox_then_deletes_the_unit() {
        let mut running = new_session();
        running.state = State::Ready;
        running.sandbox_id = "box-1".into();
        let store = Arc::new(FakeStore::with(&running));
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_destroy()
            .with(eq("box-1"))
            .times(1)
            .returning(|_| Ok(()));
        let bench = bench(store.clone(), sandbox, MockCheckout::new(), connected());

        let stopped = bench.delete("u1", "ana").await.unwrap();

        assert_eq!(stopped.unwrap().state, State::Stopped);
        assert_eq!(store.deleted.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn delete_without_a_session_deletes_the_unit() {
        let store = Arc::new(FakeStore::default());
        let bench = bench(
            store.clone(),
            MockSandbox::new(),
            MockCheckout::new(),
            connected(),
        );

        assert!(bench.delete("u1", "ana").await.unwrap().is_none());
        assert_eq!(store.deleted.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn delete_with_a_sandbox_that_cannot_be_destroyed_keeps_the_unit() {
        let mut running = new_session();
        running.state = State::Ready;
        running.sandbox_id = "box-1".into();
        let store = Arc::new(FakeStore::with(&running));
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_destroy()
            .returning(|_| Err(fb_workbench::Error::Backend("docker is down".into())));
        let bench = bench(store.clone(), sandbox, MockCheckout::new(), connected());

        assert!(matches!(
            bench.delete("u1", "ana").await,
            Err(DeleteError::SandboxHeld)
        ));
        assert!(store.deleted.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn delete_reports_a_store_that_cannot_list_the_sandboxes() {
        let store = Arc::new(FakeStore::default());
        store
            .fail_listing
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let bench = bench(
            store.clone(),
            MockSandbox::new(),
            MockCheckout::new(),
            connected(),
        );

        assert!(matches!(
            bench.delete("u1", "ana").await,
            Err(DeleteError::Store(_))
        ));
        assert!(store.deleted.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn delete_of_a_unit_the_caller_cannot_see_is_not_found() {
        let store = Arc::new(FakeStore::default());
        let bench = Workbench::new(
            store.clone(),
            Records {
                units: Arc::new(units_returning(Some(unit(Place::Workbench, "bob")))),
                projects: Arc::new(projects()),
                skills: Arc::new(no_skills()),
                runs: Arc::new(MockUnitRuns::new()),
            },
            Arc::new(MockSandbox::new()),
            Arc::new(MockCheckout::new()),
            Arc::new(connected()),
            settings(),
        );

        assert!(matches!(
            bench.delete("u1", "ana").await,
            Err(DeleteError::NoUnit)
        ));
        assert!(store.deleted.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn stop_refuses_what_is_not_stoppable() {
        let ended = {
            let mut s = new_session();
            s.state = State::Failed;
            s
        };
        let no_session = bench(
            Arc::new(FakeStore::default()),
            MockSandbox::new(),
            MockCheckout::new(),
            connected(),
        );
        assert!(matches!(
            no_session.stop("u1", "ana").await,
            Err(StopError::NoActive)
        ));
        let after_failure = bench(
            Arc::new(FakeStore::with(&ended)),
            MockSandbox::new(),
            MockCheckout::new(),
            connected(),
        );
        assert!(matches!(
            after_failure.stop("u1", "ana").await,
            Err(StopError::NoActive)
        ));
        let theirs = Workbench::new(
            Arc::new(FakeStore::default()),
            Records {
                units: Arc::new(units_returning(Some(unit(Place::Workbench, "bob")))),
                projects: Arc::new(projects()),
                skills: Arc::new(no_skills()),
                runs: Arc::new(MockUnitRuns::new()),
            },
            Arc::new(MockSandbox::new()),
            Arc::new(MockCheckout::new()),
            Arc::new(connected()),
            settings(),
        );
        assert!(matches!(
            theirs.stop("u1", "ana").await,
            Err(StopError::NoUnit)
        ));
    }

    #[tokio::test]
    async fn reconcile_destroys_every_ended_sandbox_and_keeps_those_it_could_not() {
        let mut one = new_session();
        one.id = "s-one".into();
        one.state = State::Stopped;
        one.sandbox_id = "box-a".into();
        let mut two = one.clone();
        two.id = "s-two".into();
        two.sandbox_id = "box-b".into();
        let store = Arc::new(FakeStore::default());
        store.sessions.lock().unwrap().insert(one.id.clone(), one);
        store.sessions.lock().unwrap().insert(two.id.clone(), two);
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_destroy()
            .with(eq("box-a"))
            .returning(|_| Ok(()));
        sandbox
            .expect_destroy()
            .with(eq("box-b"))
            .returning(|_| Err(WbError::Backend("docker down".into())));
        let bench = bench(store.clone(), sandbox, MockCheckout::new(), connected());

        assert_eq!(bench.reconcile().await.unwrap(), 1);

        assert_eq!(*store.released.lock().unwrap(), vec!["s-one".to_string()]);
        assert_eq!(store.get("s-two").sandbox_id, "box-b");
    }

    fn ready(id: &str, sandbox_id: &str) -> Session {
        let mut session = new_session();
        session.id = id.into();
        session.state = State::Ready;
        session.step = None;
        session.sandbox_id = sandbox_id.into();
        session
    }

    #[tokio::test]
    async fn a_ready_session_whose_sandbox_stopped_ends_failed() {
        let store = Arc::new(FakeStore::with(&ready("s-gone", "box-gone")));
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_running()
            .with(eq("box-gone"))
            .returning(|_| Ok(false));
        sandbox
            .expect_destroy()
            .with(eq("box-gone"))
            .times(1)
            .returning(|_| Ok(()));
        let bench = bench(store.clone(), sandbox, MockCheckout::new(), connected());

        assert_eq!(bench.reconcile().await.unwrap(), 1);

        let ended = store.get("s-gone");
        assert_eq!(ended.state, State::Failed);
        assert_eq!(ended.step, None);
        assert_eq!(ended.reason, "the sandbox stopped: start the worker again");
        assert!(ended.ended_at.is_some());
        assert_eq!(*store.released.lock().unwrap(), vec!["s-gone".to_string()]);
    }

    #[tokio::test]
    async fn a_ready_session_whose_sandbox_runs_is_kept() {
        let store = Arc::new(FakeStore::with(&ready("s-up", "box-up")));
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_running()
            .with(eq("box-up"))
            .returning(|_| Ok(true));
        sandbox.expect_destroy().never();
        let bench = bench(store.clone(), sandbox, MockCheckout::new(), connected());

        assert_eq!(bench.reconcile().await.unwrap(), 0);

        let kept = store.get("s-up");
        assert_eq!(kept.state, State::Ready);
        assert_eq!(kept.sandbox_id, "box-up");
    }

    #[tokio::test]
    async fn a_sandbox_that_cannot_be_checked_keeps_its_session() {
        let store = Arc::new(FakeStore::with(&ready("s-unknown", "box-unknown")));
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_running()
            .returning(|_| Err(WbError::Backend("docker down".into())));
        sandbox.expect_destroy().never();
        let bench = bench(store.clone(), sandbox, MockCheckout::new(), connected());

        assert_eq!(bench.reconcile().await.unwrap(), 0);

        assert_eq!(store.get("s-unknown").state, State::Ready);
    }

    fn service(store: Arc<FakeStore>, sandbox: MockSandbox) -> Service {
        let sandbox: Arc<dyn Sandbox> = Arc::new(sandbox);
        let workbench = Workbench::new(
            store.clone(),
            Records {
                units: Arc::new(units_returning(Some(unit(Place::Workbench, "ana")))),
                projects: Arc::new(projects()),
                skills: Arc::new(no_skills()),
                runs: Arc::new(MockUnitRuns::new()),
            },
            Arc::clone(&sandbox),
            Arc::new(MockCheckout::new()),
            Arc::new(connected()),
            settings(),
        );
        Service {
            claude: ClaudeConnect::new(
                Arc::clone(&sandbox),
                Arc::new(fb_workbench::MockClaudeTokens::new()),
                "img".into(),
            ),
            workbench: Arc::new(workbench),
            terminals: Terminals::new(Arc::clone(&sandbox), Arc::new(connected())),
            store,
            sandbox,
        }
    }

    #[tokio::test]
    async fn opening_a_terminal_in_a_stopped_sandbox_ends_the_session() {
        let session = ready("s-gone", "box-gone");
        let store = Arc::new(FakeStore::with(&session));
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_running()
            .with(eq("box-gone"))
            .returning(|_| Ok(false));
        sandbox.expect_open_terminal().never();
        let service = service(store.clone(), sandbox);

        let opened = service.open_terminal(&session, Kind::Shell).await;

        assert!(matches!(opened, Err(AttachError::NotAvailable)));
        let ended = store.get("s-gone");
        assert_eq!(ended.state, State::Failed);
        assert_eq!(ended.reason, "the sandbox stopped: start the worker again");
    }

    #[tokio::test]
    async fn running_a_command_in_a_stopped_sandbox_ends_the_session() {
        let session = ready("s-gone", "box-gone");
        let store = Arc::new(FakeStore::with(&session));
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_running()
            .with(eq("box-gone"))
            .returning(|_| Ok(false));
        sandbox.expect_open_terminal().never();
        let service = service(store.clone(), sandbox);
        let command = fb_workbench::Command::parse("", "shell", "make dev").unwrap();

        let ran = service.run_command(&session, &command).await;

        assert!(matches!(ran, Err(AttachError::NotAvailable)));
        assert_eq!(store.get("s-gone").state, State::Failed);
    }

    #[tokio::test]
    async fn opening_a_terminal_in_a_running_sandbox_opens_it() {
        let session = ready("s-up", "box-up");
        let store = Arc::new(FakeStore::with(&session));
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_running()
            .with(eq("box-up"))
            .returning(|_| Ok(true));
        sandbox
            .expect_open_terminal()
            .times(1)
            .returning(|_, _, _, _| Err(WbError::Backend("no pty".into())));
        let service = service(store.clone(), sandbox);

        let opened = service.open_terminal(&session, Kind::Shell).await;

        assert!(matches!(opened, Err(AttachError::Backend(_))));
        assert_eq!(store.get("s-up").state, State::Ready);
    }

    fn delivered(changes: Option<&str>) -> MockUnitRuns {
        let changes = changes.map(str::to_owned);
        let mut runs = MockUnitRuns::new();
        runs.expect_changes_of()
            .returning(move |_| Ok(changes.clone()));
        runs
    }

    fn previewer(
        store: Arc<FakeStore>,
        sandbox: MockSandbox,
        checkout: MockCheckout,
        place: Place,
        runs: MockUnitRuns,
    ) -> Workbench {
        let holder = if place == Place::Workbench { "ana" } else { "" };
        Workbench::new(
            store,
            Records {
                units: Arc::new(units_returning(Some(unit(place, holder)))),
                projects: Arc::new(projects()),
                skills: Arc::new(MockSkillStore::new()),
                runs: Arc::new(runs),
            },
            Arc::new(sandbox),
            Arc::new(checkout),
            Arc::new(connected()),
            settings(),
        )
    }

    #[rstest::rstest]
    #[case::on_a_workbench(Place::Workbench, Some("patch"), "not in a factory")]
    #[case::without_changes(Place::Factory, None, "no changes")]
    #[tokio::test]
    async fn a_preview_needs_a_factory_unit_with_changes(
        #[case] place: Place,
        #[case] changes: Option<&str>,
        #[case] refusal: &str,
    ) {
        let bench = previewer(
            Arc::new(FakeStore::default()),
            MockSandbox::new(),
            MockCheckout::new(),
            place,
            delivered(changes),
        );
        let err = bench.begin_preview("u1", "ana").await.unwrap_err();
        assert!(err.to_string().contains(refusal), "{err}");
    }

    #[tokio::test]
    async fn a_preview_runs_the_project_with_the_changes_and_no_agent() {
        let store = Arc::new(FakeStore::default());
        let mut sandbox = MockSandbox::new();
        sandbox
            .expect_create()
            .withf(|spec| spec.agent_homes.is_empty() && spec.domains == ["ops.example"])
            .returning(|_| Ok("box-1".into()));
        sandbox.expect_copy_in().returning(|_, _| Ok(()));
        sandbox.expect_allow().returning(|_, _| Ok(()));
        sandbox.expect_exec().returning(|_, _| {
            Ok(Exec {
                success: true,
                output: String::new(),
            })
        });
        sandbox.expect_spawn().returning(|_, _| Ok(()));
        sandbox.expect_port_open().returning(|_, _| Ok(true));
        let mut checkout = checkout_of(checked(&[], None));
        checkout
            .expect_apply()
            .withf(|_, changes| changes == "patch")
            .times(1)
            .returning(|_, _| Ok(checked(&["package.json"], Some(DEV))));
        let bench = previewer(
            store.clone(),
            sandbox,
            checkout,
            Place::Factory,
            delivered(Some("patch")),
        );

        let session = bench.begin_preview("u1", "ana").await.unwrap();
        bench.run(session.clone()).await;

        let ready = store.get(&session.id);
        assert_eq!(ready.state, State::Ready, "{}", ready.reason);
        assert_eq!(ready.preview_port, Some(3000));
    }

    #[tokio::test]
    async fn a_preview_of_a_project_nothing_can_run_fails_and_says_why() {
        let store = Arc::new(FakeStore::default());
        let mut sandbox = a_sandbox_for_any_agent();
        sandbox.expect_destroy().returning(|_| Ok(()));
        let mut checkout = checkout_of(checked(&["README.md"], None));
        checkout
            .expect_apply()
            .returning(|_, _| Ok(checked(&["README.md"], None)));
        let bench = previewer(
            store.clone(),
            sandbox,
            checkout,
            Place::Factory,
            delivered(Some("patch")),
        );

        let session = bench.begin_preview("u1", "ana").await.unwrap();
        bench.run(session.clone()).await;

        let failed = store.get(&session.id);
        assert_eq!(failed.state, State::Failed);
        assert!(failed.reason.contains(".forgebox.yml"), "{}", failed.reason);
    }
}
