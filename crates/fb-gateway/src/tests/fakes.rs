use fb_engine::claude::ConnectError;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use chrono::{DateTime, Utc};
use fb_auth::Role;
use fb_events::Event;
use fb_github::{Account, Conversion, Device, Repository, Secret, Sign};
use fb_sdk::{
    AgentFilter, AgentRecord, AgentStore, AppFilter, AppRecord, AppStore, AutomationFilter,
    AutomationRecord, AutomationStore, Error, Message, ProviderRecord, ProviderStore, Result,
    SessionFilter, SessionRecord, SessionStore, TaskFilter, TaskRecord, TaskStore, UserRecord,
    UserStore,
};
use fb_storage::{
    Addition, Attach, Attachment, AttachmentInfo, CommandStore, Direction, Edit, Entry, Exit,
    Factory, FactoryStore, GitHubApp, GitHubAppStore, GitHubConnection, GitHubConnectionStore,
    Handoff, Kept, Line, Move, Note, Place, Project, ProjectCommand, ProjectStore, RecordKind,
    Removal, Revision, Rewrite, Saved, Scope, Shift, SignIn, SignInStore, Skill, SkillRef,
    SkillStore, SkillUse, Unit, UnitFilter, UnitJournal, UnitRecord, UnitState, UnitStore, Usage,
};
use http_body_util::BodyExt;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

use crate::dashboard::Dashboard;
use crate::ports::{Accounts, BoxError, GitHub, TaskDispatcher, TaskTokenResolver, WorkbenchApi};
use crate::server::Server;
use crate::state::Deps;

#[derive(Default)]
pub struct MemStore {
    state: Mutex<State>,
    pub fail: AtomicBool,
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

#[derive(Default)]
pub struct MemWork {
    state: Mutex<WorkState>,
    pub fail: AtomicBool,
}

#[derive(Default)]
pub struct WorkState {
    pub projects: Vec<Project>,
    pub units: Vec<Unit>,
    pub handoffs: Vec<Handoff>,
    pub records: Vec<UnitRecord>,
    pub runs: Vec<fb_storage::UnitRun>,
    pub diagnoses: Vec<fb_storage::Diagnosis>,
    pub attachments: Vec<(String, Attachment)>,
    pub factories: Vec<Factory>,
    pub skills: Vec<Skill>,
    pub commands: Vec<ProjectCommand>,
    pub disabled: HashMap<String, Vec<String>>,
}

impl MemWork {
    pub fn lock(&self) -> MutexGuard<'_, WorkState> {
        self.state.lock().unwrap()
    }

    fn check(&self) -> fb_storage::Result<()> {
        if self.fail.load(Ordering::SeqCst) {
            Err(fb_storage::Error::Data {
                context: "fake work store",
                message: "database is down".to_owned(),
            })
        } else {
            Ok(())
        }
    }

    fn change(
        &self,
        id: &str,
        allowed: impl FnOnce(&Unit, &WorkState) -> bool,
        apply: impl FnOnce(&mut Unit) -> Option<Handoff>,
    ) -> fb_storage::Result<Move> {
        self.check()?;
        let mut st = self.lock();
        let Some(index) = st.units.iter().position(|u| u.id == id) else {
            return Ok(Move::Missing);
        };
        if !allowed(&st.units[index], &st) {
            return Ok(Move::Refused(st.units[index].clone()));
        }
        let handoff = apply(&mut st.units[index]);
        st.units[index].updated_at = Utc::now();
        let unit = st.units[index].clone();
        st.handoffs.extend(handoff);
        Ok(Move::Moved(unit))
    }
}

fn handoff(unit: &Unit, direction: Direction, user_id: &str) -> Handoff {
    Handoff {
        id: uuid::Uuid::new_v4().to_string(),
        unit_id: unit.id.clone(),
        direction,
        user_id: user_id.to_owned(),
        at: Utc::now(),
        factory_id: unit.factory_id.clone(),
        line_id: unit.line_id.clone(),
        node_id: unit.node_id.clone(),
        state: unit.state,
        reason: unit.reason.clone(),
    }
}

#[async_trait]
impl UnitStore for MemWork {
    async fn create_unit(&self, unit: &Unit) -> fb_storage::Result<()> {
        self.check()?;
        let mut st = self.lock();
        st.units.push(unit.clone());
        st.records.push(UnitRecord::about(
            unit,
            RecordKind::Opened,
            &unit.created_by,
            &unit.request,
        ));
        Ok(())
    }

    async fn get_unit(&self, id: &str) -> fb_storage::Result<Option<Unit>> {
        self.check()?;
        Ok(self.lock().units.iter().find(|u| u.id == id).cloned())
    }

    async fn list_units(&self, filter: &UnitFilter) -> fb_storage::Result<Vec<Unit>> {
        self.check()?;
        let kept = self
            .lock()
            .units
            .iter()
            .filter(|u| filter.keeps(u))
            .cloned()
            .collect();
        Ok(filter.search.page(kept))
    }

    async fn edit_unit(&self, id: &str, holder: &str, edit: &Edit) -> fb_storage::Result<Move> {
        self.change(
            id,
            |unit, _| unit.on_workbench_of(holder),
            |unit| {
                if let Some(title) = &edit.title {
                    unit.title.clone_from(title);
                }
                if let Some(request) = &edit.request {
                    unit.request.clone_from(request);
                }
                if let Some(branch) = &edit.branch {
                    unit.branch.clone_from(branch);
                }
                None
            },
        )
    }

    async fn take_unit(&self, id: &str, user_id: &str) -> fb_storage::Result<Move> {
        let before = self.lock().units.iter().find(|u| u.id == id).cloned();
        let outcome = self.change(
            id,
            |unit, _| {
                unit.place == Place::Factory && unit.state.is_some_and(UnitState::can_be_taken)
            },
            |unit| {
                let left = handoff(unit, Direction::Take, user_id);
                unit.place = Place::Workbench;
                unit.holder = user_id.to_owned();
                unit.factory_id.clear();
                unit.line_id.clear();
                unit.node_id.clear();
                unit.state = None;
                Some(left)
            },
        );
        if let (Ok(Move::Moved(_)), Some(left)) = (&outcome, before) {
            let mut record = UnitRecord::about(&left, RecordKind::Taken, user_id, &left.reason);
            record.from_state = left.state;
            record.to_state = None;
            self.lock().records.push(record);
        }
        outcome
    }

    async fn relaunch_unit(&self, id: &str, _user_id: &str) -> fb_storage::Result<Move> {
        self.change(
            id,
            |unit, _| unit.place == Place::Factory && unit.state == Some(UnitState::Stalled),
            |unit| {
                unit.state = Some(UnitState::InProgress);
                unit.reason.clear();
                None
            },
        )
    }

    async fn replay_unit(&self, id: &str, user_id: &str, run_id: &str) -> fb_storage::Result<Move> {
        let source = self
            .lock()
            .runs
            .iter()
            .find(|run| run.id == run_id && run.unit_id == id)
            .map(|run| (run.factory_id.clone(), run.line_id.clone()));
        let Some((factory_id, line_id)) = source else {
            return self.change(id, |_, _| false, |_| None);
        };
        self.change(
            id,
            |unit, _| {
                unit.on_workbench_of(user_id)
                    || (unit.place == Place::Factory && unit.state != Some(UnitState::InProgress))
            },
            |unit| {
                unit.place = Place::Factory;
                unit.holder.clear();
                unit.factory_id.clone_from(&factory_id);
                unit.line_id.clone_from(&line_id);
                unit.state = Some(UnitState::InProgress);
                unit.reason.clear();
                None
            },
        )
    }

    async fn continue_unit(&self, id: &str, _user_id: &str) -> fb_storage::Result<Move> {
        self.change(
            id,
            |unit, _| unit.place == Place::Factory && unit.state == Some(UnitState::Waiting),
            |unit| {
                unit.state = Some(UnitState::InProgress);
                unit.reason.clear();
                None
            },
        )
    }

    async fn cancel_unit(&self, id: &str, _user_id: &str) -> fb_storage::Result<Move> {
        self.change(
            id,
            |unit, _| unit.place == Place::Factory && unit.state == Some(UnitState::InProgress),
            |unit| {
                unit.state = Some(UnitState::Stalled);
                unit.reason = "Cancelled".into();
                None
            },
        )
    }

    async fn send_unit(
        &self,
        id: &str,
        user_id: &str,
        factory_id: &str,
        line_id: &str,
    ) -> fb_storage::Result<Move> {
        let outcome = self.change(
            id,
            |unit, st| {
                unit.on_workbench_of(user_id)
                    && st.factories.iter().any(|f| {
                        f.id == factory_id && f.project_id == unit.project_id && f.has_line(line_id)
                    })
            },
            |unit| {
                unit.place = Place::Factory;
                unit.holder.clear();
                unit.factory_id = factory_id.to_owned();
                unit.line_id = line_id.to_owned();
                unit.node_id.clear();
                unit.state = Some(UnitState::InProgress);
                unit.reason.clear();
                Some(handoff(unit, Direction::Send, user_id))
            },
        );
        if let Ok(Move::Moved(unit)) = &outcome {
            self.lock()
                .records
                .push(UnitRecord::about(unit, RecordKind::Sent, user_id, ""));
        }
        outcome
    }

    async fn reject_unit(&self, id: &str, user_id: &str, reason: &str) -> fb_storage::Result<Move> {
        let outcome = self.change(
            id,
            |unit, _| {
                unit.place == Place::Factory && unit.state.is_some_and(UnitState::can_be_rejected)
            },
            |unit| {
                unit.state = Some(UnitState::Rejected);
                unit.reason = reason.to_owned();
                None
            },
        );
        if let Ok(Move::Moved(unit)) = &outcome {
            let mut record = UnitRecord::about(unit, RecordKind::State, user_id, reason);
            record.from_state = Some(UnitState::InProgress);
            self.lock().records.push(record);
        }
        outcome
    }

    async fn list_handoffs(&self, unit_id: &str) -> fb_storage::Result<Vec<Handoff>> {
        self.check()?;
        Ok(self
            .lock()
            .handoffs
            .iter()
            .filter(|h| h.unit_id == unit_id)
            .cloned()
            .collect())
    }
}

#[async_trait]
impl ProjectStore for MemWork {
    async fn create_project(&self, project: &Project) -> fb_storage::Result<Addition> {
        self.check()?;
        let mut st = self.lock();
        if st
            .projects
            .iter()
            .any(|p| p.repository == project.repository)
        {
            return Ok(Addition::Duplicate);
        }
        st.projects.push(project.clone());
        Ok(Addition::Added)
    }

    async fn get_project(&self, id: &str) -> fb_storage::Result<Option<Project>> {
        self.check()?;
        Ok(self.lock().projects.iter().find(|p| p.id == id).cloned())
    }

    async fn list_projects(&self) -> fb_storage::Result<Vec<Project>> {
        self.check()?;
        Ok(self.lock().projects.clone())
    }

    async fn delete_project(&self, id: &str) -> fb_storage::Result<Removal> {
        self.check()?;
        let mut st = self.lock();
        if !st.projects.iter().any(|p| p.id == id) {
            return Ok(Removal::Missing);
        }
        if st.units.iter().any(|u| u.project_id == id)
            || st.factories.iter().any(|f| f.project_id == id)
        {
            return Ok(Removal::InUse);
        }
        st.projects.retain(|p| p.id != id);
        Ok(Removal::Removed)
    }
}

#[async_trait]
impl FactoryStore for MemWork {
    async fn create_factory(&self, factory: &Factory) -> fb_storage::Result<()> {
        self.check()?;
        self.lock().factories.push(factory.clone());
        Ok(())
    }

    async fn get_factory(&self, id: &str) -> fb_storage::Result<Option<Factory>> {
        self.check()?;
        Ok(self.lock().factories.iter().find(|f| f.id == id).cloned())
    }

    async fn list_factories<'a>(
        &self,
        project_id: Option<&'a str>,
    ) -> fb_storage::Result<Vec<Factory>> {
        self.check()?;
        Ok(self
            .lock()
            .factories
            .iter()
            .filter(|f| project_id.is_none_or(|id| f.project_id == id))
            .cloned()
            .collect())
    }

    async fn revise_factory(
        &self,
        id: &str,
        name: &str,
        entries: &[Entry],
        exits: &[Exit],
        lines: &[Line],
        at: DateTime<Utc>,
    ) -> fb_storage::Result<Revision> {
        self.check()?;
        let mut st = self.lock();
        let Some(index) = st.factories.iter().position(|f| f.id == id) else {
            return Ok(Revision::Missing);
        };
        let held: Vec<String> = st
            .units
            .iter()
            .filter(|u| u.place == Place::Factory && u.factory_id == id)
            .map(|u| u.line_id.clone())
            .collect();
        if held
            .iter()
            .any(|held| !lines.iter().any(|l| &l.automation_id == held))
        {
            return Ok(Revision::InUse);
        }
        let factory = &mut st.factories[index];
        let mut previous = std::mem::take(&mut factory.lines);
        factory.lines = lines
            .iter()
            .map(|line| {
                let skills = previous
                    .iter()
                    .position(|l| l.automation_id == line.automation_id)
                    .map(|at| previous.swap_remove(at).skills)
                    .unwrap_or_default();
                Line {
                    skills,
                    ..line.clone()
                }
            })
            .collect();
        factory.name = name.to_owned();
        factory.entries = entries.to_vec();
        factory.exits = exits.to_vec();
        factory.updated_at = at;
        Ok(Revision::Revised(Box::new(factory.clone())))
    }

    async fn delete_factory(&self, id: &str) -> fb_storage::Result<Removal> {
        self.check()?;
        let mut st = self.lock();
        if !st.factories.iter().any(|f| f.id == id) {
            return Ok(Removal::Missing);
        }
        if st
            .units
            .iter()
            .any(|u| u.place == Place::Factory && u.factory_id == id)
        {
            return Ok(Removal::InUse);
        }
        st.factories.retain(|f| f.id != id);
        Ok(Removal::Removed)
    }
}

#[async_trait]
impl CommandStore for MemWork {
    async fn add_command(&self, new: &ProjectCommand) -> fb_storage::Result<Kept> {
        self.check()?;
        let mut st = self.lock();
        if st.commands.iter().any(|other| {
            other.project_id == new.project_id && other.command.name() == new.command.name()
        }) {
            return Ok(Kept::NameTaken);
        }
        st.commands.push(new.clone());
        Ok(Kept::Kept(new.clone()))
    }

    async fn get_command(
        &self,
        project_id: &str,
        id: &str,
    ) -> fb_storage::Result<Option<ProjectCommand>> {
        self.check()?;
        Ok(self
            .lock()
            .commands
            .iter()
            .find(|c| c.project_id == project_id && c.id == id)
            .cloned())
    }

    async fn list_commands(&self, project_id: &str) -> fb_storage::Result<Vec<ProjectCommand>> {
        self.check()?;
        let mut commands = self.lock().commands.clone();
        commands.retain(|c| c.project_id == project_id);
        Ok(commands)
    }

    async fn revise_command(
        &self,
        project_id: &str,
        id: &str,
        revised: &fb_workbench::Command,
    ) -> fb_storage::Result<Kept> {
        self.check()?;
        let mut st = self.lock();
        if st.commands.iter().any(|other| {
            other.project_id == project_id
                && other.id != id
                && other.command.name() == revised.name()
        }) {
            return Ok(Kept::NameTaken);
        }
        match st
            .commands
            .iter_mut()
            .find(|c| c.project_id == project_id && c.id == id)
        {
            Some(found) => {
                found.command = revised.clone();
                Ok(Kept::Kept(found.clone()))
            }
            None => Ok(Kept::Missing),
        }
    }

    async fn remove_command(&self, project_id: &str, id: &str) -> fb_storage::Result<Removal> {
        self.check()?;
        let mut st = self.lock();
        let before = st.commands.len();
        st.commands
            .retain(|c| c.project_id != project_id || c.id != id);
        Ok(if st.commands.len() < before {
            Removal::Removed
        } else {
            Removal::Missing
        })
    }
}

#[async_trait]
impl SkillStore for MemWork {
    async fn create_skill(&self, skill: &Skill) -> fb_storage::Result<Saved> {
        self.check()?;
        let mut st = self.lock();
        let taken = st.skills.iter().any(|other| {
            other.project_id == skill.project_id
                && other.name == skill.name
                && match skill.scope {
                    Scope::Project => other.scope == Scope::Project,
                    Scope::Personal => other.scope == Scope::Project || other.owner == skill.owner,
                }
        });
        if taken {
            return Ok(Saved::NameTaken);
        }
        st.skills.push(skill.clone());
        Ok(Saved::Saved(skill.clone()))
    }

    async fn get_skill(&self, id: &str) -> fb_storage::Result<Option<Skill>> {
        self.check()?;
        Ok(self.lock().skills.iter().find(|s| s.id == id).cloned())
    }

    async fn list_skills(&self, project_id: &str, user_id: &str) -> fb_storage::Result<Vec<Skill>> {
        self.check()?;
        let mut skills: Vec<Skill> = self
            .lock()
            .skills
            .iter()
            .filter(|s| s.project_id == project_id && s.visible_to(user_id))
            .cloned()
            .collect();
        skills.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(skills)
    }

    async fn rewrite_skill(
        &self,
        id: &str,
        user_id: &str,
        rewrite: &Rewrite,
    ) -> fb_storage::Result<Saved> {
        self.check()?;
        let mut st = self.lock();
        let Some(index) = st
            .skills
            .iter()
            .position(|s| s.id == id && s.visible_to(user_id))
        else {
            return Ok(Saved::Missing);
        };
        if let Some(name) = &rewrite.name {
            let current = st.skills[index].clone();
            let clash = st.skills.iter().any(|other| {
                other.id != current.id
                    && other.project_id == current.project_id
                    && other.name == name.as_str()
                    && (other.scope == Scope::Project
                        || (current.scope == Scope::Personal && other.owner == current.owner))
            });
            if clash {
                return Ok(Saved::NameTaken);
            }
            st.skills[index].name = name.as_str().to_owned();
        }
        if let Some(description) = &rewrite.description {
            st.skills[index].description.clone_from(description);
        }
        if let Some(instructions) = &rewrite.instructions {
            st.skills[index].instructions.clone_from(instructions);
        }
        st.skills[index].updated_at = Utc::now();
        Ok(Saved::Saved(st.skills[index].clone()))
    }

    async fn share_skill(&self, id: &str, user_id: &str) -> fb_storage::Result<Shift> {
        self.check()?;
        let mut st = self.lock();
        let Some(index) = st
            .skills
            .iter()
            .position(|s| s.id == id && s.visible_to(user_id))
        else {
            return Ok(Shift::Missing);
        };
        let current = st.skills[index].clone();
        if current.scope == Scope::Project {
            return Ok(Shift::Refused(current));
        }
        if st.skills.iter().any(|other| {
            other.project_id == current.project_id
                && other.scope == Scope::Project
                && other.name == current.name
        }) {
            return Ok(Shift::NameTaken);
        }
        st.skills[index].scope = Scope::Project;
        st.skills[index].owner = String::new();
        Ok(Shift::Shifted(st.skills[index].clone()))
    }

    async fn unshare_skill(&self, id: &str, user_id: &str) -> fb_storage::Result<Shift> {
        self.check()?;
        let mut st = self.lock();
        let Some(index) = st
            .skills
            .iter()
            .position(|s| s.id == id && s.visible_to(user_id))
        else {
            return Ok(Shift::Missing);
        };
        let current = st.skills[index].clone();
        if current.scope == Scope::Personal {
            return Ok(Shift::Refused(current));
        }
        if st.skills.iter().any(|other| {
            other.project_id == current.project_id
                && other.scope == Scope::Personal
                && other.owner == user_id
                && other.name == current.name
        }) {
            return Ok(Shift::NameTaken);
        }
        st.skills[index].scope = Scope::Personal;
        st.skills[index].owner = user_id.to_owned();
        for factory in &mut st.factories {
            for line in &mut factory.lines {
                line.skills.retain(|r| r.id != id);
            }
        }
        Ok(Shift::Shifted(st.skills[index].clone()))
    }

    async fn delete_skill(&self, id: &str, user_id: &str) -> fb_storage::Result<Removal> {
        self.check()?;
        let mut st = self.lock();
        if !st
            .skills
            .iter()
            .any(|s| s.id == id && s.visible_to(user_id))
        {
            return Ok(Removal::Missing);
        }
        st.skills.retain(|s| s.id != id);
        for factory in &mut st.factories {
            for line in &mut factory.lines {
                line.skills.retain(|r| r.id != id);
            }
        }
        Ok(Removal::Removed)
    }

    async fn skill_uses(&self, id: &str) -> fb_storage::Result<Vec<SkillUse>> {
        self.check()?;
        let st = self.lock();
        let mut uses = Vec::new();
        for factory in &st.factories {
            for line in &factory.lines {
                if line.skills.iter().any(|r| r.id == id) {
                    uses.push(SkillUse {
                        factory_id: factory.id.clone(),
                        factory_name: factory.name.clone(),
                        automation_id: line.automation_id.clone(),
                        line_name: line.name.clone(),
                    });
                }
            }
        }
        Ok(uses)
    }

    async fn set_line_skills(
        &self,
        factory_id: &str,
        automation_id: &str,
        skill_ids: &[String],
    ) -> fb_storage::Result<Attach> {
        self.check()?;
        let mut st = self.lock();
        let mut refs = Vec::new();
        for skill_id in skill_ids {
            match st
                .skills
                .iter()
                .find(|s| &s.id == skill_id && s.scope == Scope::Project)
            {
                Some(skill) => refs.push(SkillRef {
                    id: skill.id.clone(),
                    name: skill.name.clone(),
                    description: skill.description.clone(),
                }),
                None => return Ok(Attach::Refused(skill_id.clone())),
            }
        }
        let Some(line) = st
            .factories
            .iter_mut()
            .filter(|f| f.id == factory_id)
            .flat_map(|f| f.lines.iter_mut())
            .find(|l| l.automation_id == automation_id)
        else {
            return Ok(Attach::Missing);
        };
        line.skills = refs;
        Ok(Attach::Set)
    }

    async fn disabled_skills(&self, unit_id: &str) -> fb_storage::Result<Vec<String>> {
        self.check()?;
        Ok(self
            .lock()
            .disabled
            .get(unit_id)
            .cloned()
            .unwrap_or_default())
    }

    async fn set_disabled_skills(
        &self,
        unit_id: &str,
        skill_ids: &[String],
    ) -> fb_storage::Result<()> {
        self.check()?;
        self.lock()
            .disabled
            .insert(unit_id.to_owned(), skill_ids.to_vec());
        Ok(())
    }
}

#[derive(Default)]
pub struct MemGitHubApps {
    state: Mutex<Vec<GitHubApp>>,
    pub fail: AtomicBool,
}

impl MemGitHubApps {
    pub fn lock(&self) -> MutexGuard<'_, Vec<GitHubApp>> {
        self.state.lock().unwrap()
    }

    fn check(&self) -> fb_storage::Result<()> {
        if self.fail.load(Ordering::SeqCst) {
            Err(fb_storage::Error::Data {
                context: "fake GitHub App store",
                message: "database is down".to_owned(),
            })
        } else {
            Ok(())
        }
    }
}

#[async_trait]
impl GitHubAppStore for MemGitHubApps {
    async fn create_github_app(&self, app: &GitHubApp) -> fb_storage::Result<Addition> {
        self.check()?;
        let mut apps = self.lock();
        if apps.iter().any(|a| a.app_id == app.app_id) {
            return Ok(Addition::Duplicate);
        }
        apps.push(app.clone());
        Ok(Addition::Added)
    }

    async fn list_github_apps(&self) -> fb_storage::Result<Vec<GitHubApp>> {
        self.check()?;
        Ok(self.lock().clone())
    }

    async fn delete_github_app(&self, id: &str) -> fb_storage::Result<bool> {
        self.check()?;
        let mut apps = self.lock();
        let before = apps.len();
        apps.retain(|a| a.id != id);
        Ok(apps.len() < before)
    }
}

pub const MANAGER_TOKEN: &str = "anything";

pub struct FakeAccounts {
    roles: Mutex<HashMap<String, Role>>,
    pub signed_in: Mutex<Vec<(String, String)>>,
    pub fail: AtomicBool,
}

impl Default for FakeAccounts {
    fn default() -> Self {
        Self {
            roles: Mutex::new(HashMap::from([(MANAGER_TOKEN.to_owned(), Role::Manager)])),
            signed_in: Mutex::default(),
            fail: AtomicBool::new(false),
        }
    }
}

impl FakeAccounts {
    pub fn allow(&self, token: &str, role: Role) {
        self.roles.lock().unwrap().insert(token.to_owned(), role);
    }

    fn check(&self) -> Result<(), BoxError> {
        if self.fail.load(Ordering::SeqCst) {
            Err("database is down".into())
        } else {
            Ok(())
        }
    }
}

#[async_trait]
impl Accounts for FakeAccounts {
    async fn sign_in(&self, user_id: &str, token: &str) -> Result<(), BoxError> {
        self.check()?;
        self.signed_in
            .lock()
            .unwrap()
            .push((user_id.to_owned(), token.to_owned()));
        Ok(())
    }

    async fn role(&self, token: &str) -> Result<Option<Role>, BoxError> {
        self.check()?;
        Ok(self.roles.lock().unwrap().get(token).copied())
    }
}

#[derive(Default)]
pub struct MemSignIns {
    state: Mutex<Vec<SignIn>>,
    pub fail: AtomicBool,
}

impl MemSignIns {
    pub fn lock(&self) -> MutexGuard<'_, Vec<SignIn>> {
        self.state.lock().unwrap()
    }

    fn check(&self) -> fb_storage::Result<()> {
        if self.fail.load(Ordering::SeqCst) {
            Err(fb_storage::Error::Data {
                context: "fake sign-in store",
                message: "database is down".to_owned(),
            })
        } else {
            Ok(())
        }
    }
}

#[async_trait]
impl SignInStore for MemSignIns {
    async fn create_sign_in(&self, sign_in: &SignIn) -> fb_storage::Result<()> {
        self.check()?;
        self.lock().push(sign_in.clone());
        Ok(())
    }

    async fn find_sign_in(&self, token_hash: &str) -> fb_storage::Result<Option<SignIn>> {
        self.check()?;
        Ok(self
            .lock()
            .iter()
            .find(|s| s.token_hash == token_hash)
            .cloned())
    }
}

#[derive(Default)]
pub struct MemGitHubConnections {
    state: Mutex<Vec<GitHubConnection>>,
    pub fail: AtomicBool,
}

impl MemGitHubConnections {
    pub fn lock(&self) -> MutexGuard<'_, Vec<GitHubConnection>> {
        self.state.lock().unwrap()
    }

    fn check(&self) -> fb_storage::Result<()> {
        if self.fail.load(Ordering::SeqCst) {
            Err(fb_storage::Error::Data {
                context: "fake GitHub connection store",
                message: "database is down".to_owned(),
            })
        } else {
            Ok(())
        }
    }
}

#[async_trait]
impl GitHubConnectionStore for MemGitHubConnections {
    async fn save_github_connection(
        &self,
        connection: &GitHubConnection,
    ) -> fb_storage::Result<()> {
        self.check()?;
        let mut connections = self.lock();
        match connections
            .iter_mut()
            .find(|c| c.github_id == connection.github_id)
        {
            Some(existing) => {
                existing.login.clone_from(&connection.login);
                existing.token_sealed.clone_from(&connection.token_sealed);
            }
            None => connections.push(connection.clone()),
        }
        Ok(())
    }

    async fn list_github_connections(&self) -> fb_storage::Result<Vec<GitHubConnection>> {
        self.check()?;
        Ok(self.lock().clone())
    }

    async fn delete_github_connection(&self, id: &str) -> fb_storage::Result<bool> {
        self.check()?;
        let mut connections = self.lock();
        let before = connections.len();
        connections.retain(|c| c.id != id);
        Ok(connections.len() < before)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitHubFailure {
    Device,
    CodeRefused,
    Status(u16),
    Key,
}

impl From<GitHubFailure> for fb_github::Error {
    fn from(failure: GitHubFailure) -> Self {
        match failure {
            GitHubFailure::Device => Self::Device,
            GitHubFailure::CodeRefused => Self::CodeRefused,
            GitHubFailure::Status(status) => Self::Status {
                call: "fake call",
                status,
            },
            GitHubFailure::Key => Self::Key {
                reason: "no items found".to_owned(),
            },
        }
    }
}

#[derive(Default)]
pub struct GitHubCalls {
    pub device: Option<Result<Device, GitHubFailure>>,
    pub signs: Vec<Result<Sign, GitHubFailure>>,
    pub account: Option<Result<Account, GitHubFailure>>,
    pub user_repositories: HashMap<String, Result<Vec<Repository>, GitHubFailure>>,
    pub polled: Vec<(String, String)>,
    pub tokens: Vec<String>,
    pub conversion: Option<Result<Conversion, GitHubFailure>>,
    pub repositories: HashMap<String, Result<Vec<Repository>, GitHubFailure>>,
    pub codes: Vec<String>,
    pub keys: Vec<(String, String)>,
}

#[derive(Default)]
pub struct FakeGitHub {
    state: Mutex<GitHubCalls>,
}

impl FakeGitHub {
    pub fn lock(&self) -> MutexGuard<'_, GitHubCalls> {
        self.state.lock().unwrap()
    }
}

#[async_trait]
impl GitHub for FakeGitHub {
    async fn convert(&self, code: &str) -> std::result::Result<Conversion, fb_github::Error> {
        let mut calls = self.lock();
        calls.codes.push(code.to_owned());
        match calls.conversion.clone() {
            Some(Ok(conversion)) => Ok(conversion),
            Some(Err(failure)) => Err(failure.into()),
            None => Err(fb_github::Error::CodeRefused),
        }
    }

    async fn repositories(
        &self,
        client_id: &str,
        pem: &Secret,
    ) -> std::result::Result<Vec<Repository>, fb_github::Error> {
        let mut calls = self.lock();
        calls
            .keys
            .push((client_id.to_owned(), pem.expose().to_owned()));
        match calls.repositories.get(client_id).cloned() {
            Some(Ok(repositories)) => Ok(repositories),
            Some(Err(failure)) => Err(failure.into()),
            None => Ok(Vec::new()),
        }
    }

    async fn start_device(
        &self,
        _client_id: &str,
    ) -> std::result::Result<Device, fb_github::Error> {
        match self.lock().device.clone() {
            Some(Ok(device)) => Ok(device),
            Some(Err(failure)) => Err(failure.into()),
            None => Err(fb_github::Error::Device),
        }
    }

    async fn poll_device(
        &self,
        client_id: &str,
        device_code: &Secret,
    ) -> std::result::Result<Sign, fb_github::Error> {
        let mut calls = self.lock();
        calls
            .polled
            .push((client_id.to_owned(), device_code.expose().to_owned()));
        if calls.signs.is_empty() {
            return Ok(Sign::Pending);
        }
        calls.signs.remove(0).map_err(Into::into)
    }

    async fn account(&self, token: &Secret) -> std::result::Result<Account, fb_github::Error> {
        let mut calls = self.lock();
        calls.tokens.push(token.expose().to_owned());
        match calls.account.clone() {
            Some(Ok(account)) => Ok(account),
            Some(Err(failure)) => Err(failure.into()),
            None => Err(fb_github::Error::Device),
        }
    }

    async fn user_repositories(
        &self,
        token: &Secret,
    ) -> std::result::Result<Vec<Repository>, fb_github::Error> {
        let mut calls = self.lock();
        calls.tokens.push(token.expose().to_owned());
        match calls.user_repositories.get(token.expose()).cloned() {
            Some(Ok(repositories)) => Ok(repositories),
            Some(Err(failure)) => Err(failure.into()),
            None => Ok(Vec::new()),
        }
    }
}

#[derive(Default)]
pub struct Options {
    pub secret_box: Option<Arc<fb_crypto::SecretBox>>,
    pub task_tokens: Option<Arc<dyn TaskTokenResolver>>,
    pub approvals: Option<fb_engine::Approvals>,
    pub dispatcher: Option<Arc<dyn TaskDispatcher>>,
    pub first_password: Option<String>,
    pub dashboard: Option<Dashboard>,
    pub registry: Option<Arc<fb_plugins::Registry>>,
    pub shared_app: Option<crate::SharedApp>,
    pub accounts: Option<Arc<dyn Accounts>>,
    pub workbench: Option<Arc<dyn WorkbenchApi>>,
}

pub struct FakeWorkbench {
    pub claude: Mutex<Option<bool>>,
    pub sessions: Mutex<Vec<fb_storage::workbench::Session>>,
    pub start_error: Mutex<Option<fb_engine::workbench::StartError>>,
    pub started: Mutex<Vec<(String, String, fb_workbench::Agent)>>,
    pub deleted: Mutex<Vec<String>>,
    pub delete_error: Mutex<Option<fb_engine::workbench::DeleteError>>,
    pub address: Mutex<Option<std::net::SocketAddr>>,
    pub replay: Mutex<Vec<u8>>,
    pub boot_log: Mutex<String>,
    pub terminals: Mutex<Vec<fb_engine::terminals::Info>>,
    pub offered: Mutex<Vec<fb_engine::terminals::Offered>>,
    pub opened: Mutex<Vec<fb_workbench::Kind>>,
    pub ran: Mutex<Vec<fb_workbench::Command>>,
    pub open_error: Mutex<Option<fb_engine::terminals::AttachError>>,
    pub output: tokio::sync::broadcast::Sender<fb_engine::terminals::Output>,
    pub commands: Mutex<Option<mpsc::Receiver<fb_engine::terminals::Command>>>,
}

impl Default for FakeWorkbench {
    fn default() -> Self {
        Self {
            claude: Mutex::default(),
            sessions: Mutex::default(),
            start_error: Mutex::default(),
            started: Mutex::default(),
            deleted: Mutex::default(),
            delete_error: Mutex::default(),
            address: Mutex::default(),
            replay: Mutex::default(),
            boot_log: Mutex::default(),
            terminals: Mutex::default(),
            offered: Mutex::new(vec![
                fb_engine::terminals::Offered {
                    kind: fb_workbench::Kind::Shell,
                    connected: true,
                },
                fb_engine::terminals::Offered {
                    kind: fb_workbench::Kind::Agent(fb_workbench::Agent::Copilot),
                    connected: true,
                },
                fb_engine::terminals::Offered {
                    kind: fb_workbench::Kind::Agent(fb_workbench::Agent::Claude),
                    connected: false,
                },
            ]),
            opened: Mutex::default(),
            ran: Mutex::default(),
            open_error: Mutex::default(),
            output: tokio::sync::broadcast::channel(16).0,
            commands: Mutex::default(),
        }
    }
}

impl FakeWorkbench {
    pub fn with(session: fb_storage::workbench::Session) -> Arc<Self> {
        let fake = Self::default();
        fake.sessions.lock().unwrap().push(session);
        Arc::new(fake)
    }
}

#[async_trait]
impl WorkbenchApi for FakeWorkbench {
    async fn claude_start(&self, _user_id: &str) -> Result<String, ConnectError> {
        Ok("https://claude.ai/oauth/authorize".into())
    }

    async fn claude_finish(&self, _user_id: &str, code: &str) -> Result<(), ConnectError> {
        match code {
            "" => Err(ConnectError::NoCode),
            "late" => Err(ConnectError::NoAttempt),
            _ => Ok(()),
        }
    }

    async fn claude_paste(&self, _user_id: &str, token: &str) -> Result<(), ConnectError> {
        fb_workbench::claude_token(token)
            .map(drop)
            .ok_or(ConnectError::NotAToken)
    }

    async fn claude_disconnect(&self, _user_id: &str) -> Result<(), fb_workbench::Error> {
        Ok(())
    }

    async fn claude_signed_in(&self, _user_id: &str) -> Result<bool, fb_workbench::Error> {
        self.claude
            .lock()
            .unwrap()
            .ok_or_else(|| fb_workbench::Error::Backend("docker is away".into()))
    }

    async fn preview(
        &self,
        unit_id: &str,
        user_id: &str,
    ) -> Result<fb_storage::workbench::Session, fb_engine::workbench::StartError> {
        if let Some(err) = self.start_error.lock().unwrap().take() {
            return Err(err);
        }
        Ok(fb_storage::workbench::Session::previewing(
            "p1",
            unit_id,
            user_id,
            chrono::Utc::now(),
        ))
    }

    async fn start(
        &self,
        unit_id: &str,
        user_id: &str,
        agent: fb_workbench::Agent,
    ) -> Result<fb_storage::workbench::Session, fb_engine::workbench::StartError> {
        self.started
            .lock()
            .unwrap()
            .push((unit_id.to_owned(), user_id.to_owned(), agent));
        if let Some(err) = self.start_error.lock().unwrap().take() {
            return Err(err);
        }
        let session =
            fb_storage::workbench::Session::starting("s-new", unit_id, agent, user_id, Utc::now());
        self.sessions.lock().unwrap().push(session.clone());
        Ok(session)
    }

    async fn delete(
        &self,
        unit_id: &str,
        _user_id: &str,
    ) -> Result<(), fb_engine::workbench::DeleteError> {
        if let Some(err) = self.delete_error.lock().unwrap().take() {
            return Err(err);
        }
        self.deleted.lock().unwrap().push(unit_id.to_owned());
        Ok(())
    }

    async fn stop(
        &self,
        unit_id: &str,
        _user_id: &str,
    ) -> Result<fb_storage::workbench::Session, fb_engine::workbench::StopError> {
        let mut sessions = self.sessions.lock().unwrap();
        let active = sessions
            .iter_mut()
            .find(|s| s.unit_id == unit_id && s.is_active())
            .ok_or(fb_engine::workbench::StopError::NoActive)?;
        active.state = fb_workbench::State::Stopped;
        active.step = None;
        Ok(active.clone())
    }

    async fn session_of_unit(
        &self,
        unit_id: &str,
    ) -> fb_storage::Result<Option<fb_storage::workbench::Session>> {
        Ok(self
            .sessions
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|s| s.unit_id == unit_id)
            .cloned())
    }

    async fn session(
        &self,
        id: &str,
    ) -> fb_storage::Result<Option<fb_storage::workbench::Session>> {
        Ok(self
            .sessions
            .lock()
            .unwrap()
            .iter()
            .find(|s| s.id == id)
            .cloned())
    }

    fn boot_log(&self, _session_id: &str) -> String {
        self.boot_log.lock().unwrap().clone()
    }

    async fn terminals(&self, _session_id: &str) -> Vec<fb_engine::terminals::Info> {
        self.terminals.lock().unwrap().clone()
    }

    async fn offered(
        &self,
        _session: &fb_storage::workbench::Session,
    ) -> Result<Vec<fb_engine::terminals::Offered>, fb_engine::terminals::AttachError> {
        Ok(self.offered.lock().unwrap().clone())
    }

    async fn open_terminal(
        &self,
        _session: &fb_storage::workbench::Session,
        kind: fb_workbench::Kind,
    ) -> Result<fb_engine::terminals::Info, fb_engine::terminals::AttachError> {
        if let Some(err) = self.open_error.lock().unwrap().take() {
            return Err(err);
        }
        self.opened.lock().unwrap().push(kind);
        let info = fb_engine::terminals::Info {
            id: format!("t{}", self.opened.lock().unwrap().len()),
            kind,
            activity: fb_workbench::Activity::Waiting,
            command: String::new(),
        };
        self.terminals.lock().unwrap().push(info.clone());
        Ok(info)
    }

    async fn run_command(
        &self,
        _session: &fb_storage::workbench::Session,
        command: &fb_workbench::Command,
    ) -> Result<fb_engine::terminals::Info, fb_engine::terminals::AttachError> {
        if let Some(err) = self.open_error.lock().unwrap().take() {
            return Err(err);
        }
        self.ran.lock().unwrap().push(command.clone());
        Ok(fb_engine::terminals::Info {
            id: "t-run".to_owned(),
            kind: command.kind(),
            activity: fb_workbench::Activity::Waiting,
            command: command.name().to_owned(),
        })
    }

    async fn close_terminal(&self, _session_id: &str, terminal_id: &str) -> bool {
        let mut terminals = self.terminals.lock().unwrap();
        let before = terminals.len();
        terminals.retain(|t| t.id != terminal_id);
        terminals.len() != before
    }

    async fn attach(
        &self,
        session: &fb_storage::workbench::Session,
        terminal_id: &str,
    ) -> Result<fb_engine::terminals::Attachment, fb_engine::terminals::AttachError> {
        let known = self
            .terminals
            .lock()
            .unwrap()
            .iter()
            .any(|t| t.id == terminal_id);
        if session.state != fb_workbench::State::Ready || !known {
            return Err(fb_engine::terminals::AttachError::NotAvailable);
        }
        let (control, commands) = fb_engine::terminals::Control::detached();
        *self.commands.lock().unwrap() = Some(commands);
        Ok(fb_engine::terminals::Attachment {
            replay: self.replay.lock().unwrap().clone(),
            output: self.output.subscribe(),
            control,
        })
    }

    async fn address(
        &self,
        _session: &fb_storage::workbench::Session,
        _port: u16,
    ) -> Result<std::net::SocketAddr, fb_workbench::Error> {
        self.address
            .lock()
            .unwrap()
            .ok_or_else(|| fb_workbench::Error::Backend("no address".into()))
    }
}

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

pub struct TestApp {
    pub router: Router,
    pub store: Arc<MemStore>,
    pub work: Arc<MemWork>,
    pub accounts: Arc<FakeAccounts>,
    pub github_apps: Arc<MemGitHubApps>,
    pub github_connections: Arc<MemGitHubConnections>,
    pub github: Arc<FakeGitHub>,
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
        let work = Arc::new(MemWork::default());
        let accounts = Arc::new(FakeAccounts::default());
        let github_apps = Arc::new(MemGitHubApps::default());
        let github_connections = Arc::new(MemGitHubConnections::default());
        let github = Arc::new(FakeGitHub::default());
        let registry = options.registry.unwrap_or_default();
        let (bus, events) = mpsc::channel(16);
        let server = Server::new(
            "127.0.0.1:0",
            Box::new(events),
            Deps {
                store: store.clone(),
                work: work.clone(),
                workbench: options.workbench,
                accounts: options.accounts.unwrap_or_else(|| accounts.clone()),
                github_apps: github_apps.clone(),
                github_connections: github_connections.clone(),
                github: github.clone(),
                shared_app: options.shared_app,
                registry: registry.clone(),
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
            work,
            accounts,
            github_apps,
            github_connections,
            github,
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

#[async_trait]
impl fb_storage::Diagnoses for MemWork {
    async fn open_diagnosis(&self, diagnosis: &fb_storage::Diagnosis) -> fb_storage::Result<bool> {
        self.check()?;
        let mut state = self.lock();
        let running = state.diagnoses.iter().any(|d| {
            d.unit_id == diagnosis.unit_id && d.status == fb_storage::DiagnosisStatus::Running
        });
        if !running {
            state.diagnoses.push(diagnosis.clone());
        }
        Ok(!running)
    }

    async fn claim_diagnosis(&self) -> fb_storage::Result<Option<fb_storage::Diagnosis>> {
        Ok(None)
    }

    async fn end_diagnosis(&self, _: &str, _: &fb_storage::DiagnosisEnd) -> fb_storage::Result<()> {
        Ok(())
    }

    async fn lose_diagnoses(&self, _: i64, _: &str) -> fb_storage::Result<u64> {
        Ok(0)
    }

    async fn list_diagnoses(
        &self,
        unit_id: &str,
    ) -> fb_storage::Result<Vec<fb_storage::Diagnosis>> {
        self.check()?;
        Ok(self
            .lock()
            .diagnoses
            .iter()
            .rev()
            .filter(|d| d.unit_id == unit_id)
            .cloned()
            .collect())
    }
}

#[async_trait]
impl fb_storage::UnitRuns for MemWork {
    async fn changes_of(&self, _unit_id: &str) -> fb_storage::Result<Option<String>> {
        Ok(None)
    }

    async fn claim_run<'a>(
        &self,
        _: Option<&'a str>,
    ) -> fb_storage::Result<Option<fb_storage::UnitRun>> {
        Ok(None)
    }

    async fn keep_given(&self, _: &str, _: &fb_storage::Given) -> fb_storage::Result<()> {
        Ok(())
    }

    async fn keep_left(&self, _id: &str, _left: &fb_storage::Given) -> fb_storage::Result<()> {
        Ok(())
    }

    async fn report_run(
        &self,
        _: &str,
        _: &fb_storage::Progress,
    ) -> fb_storage::Result<fb_storage::Signal> {
        Ok(fb_storage::Signal::Stop)
    }

    async fn set_paused(&self, unit_id: &str, _: bool) -> fb_storage::Result<bool> {
        Ok(unit_id == "running")
    }

    async fn finish_run(
        &self,
        _id: &str,
        _finish: &fb_storage::RunEnd,
    ) -> fb_storage::Result<Option<fb_storage::UnitRun>> {
        Ok(None)
    }

    async fn lose_runs(&self, _: i64, _: &str) -> fb_storage::Result<Vec<fb_storage::UnitRun>> {
        Ok(Vec::new())
    }

    async fn list_runs(&self, unit_id: &str) -> fb_storage::Result<Vec<fb_storage::UnitRun>> {
        self.check()?;
        Ok(self
            .lock()
            .runs
            .iter()
            .filter(|run| run.unit_id == unit_id)
            .cloned()
            .collect())
    }
}

#[async_trait]
impl UnitJournal for MemWork {
    async fn receive_request(
        &self,
        unit: &Unit,
        actor: &str,
        text: &str,
        attachments: &[Attachment],
    ) -> fb_storage::Result<()> {
        self.check()?;
        let mut st = self.lock();
        st.units.push(unit.clone());
        st.records
            .push(UnitRecord::about(unit, RecordKind::Received, actor, text));
        for attachment in attachments {
            st.attachments.push((unit.id.clone(), attachment.clone()));
        }
        Ok(())
    }

    async fn list_attachments(&self, unit_id: &str) -> fb_storage::Result<Vec<AttachmentInfo>> {
        self.check()?;
        Ok(self
            .lock()
            .attachments
            .iter()
            .filter(|(unit, _)| unit == unit_id)
            .map(|(unit, a)| AttachmentInfo {
                id: a.id.clone(),
                unit_id: unit.clone(),
                name: a.name.clone(),
                media_type: a.media_type.clone(),
                size: i64::try_from(a.bytes.len()).unwrap_or(i64::MAX),
                at: Utc::now(),
            })
            .collect())
    }

    async fn get_attachment(
        &self,
        unit_id: &str,
        id: &str,
    ) -> fb_storage::Result<Option<Attachment>> {
        self.check()?;
        Ok(self
            .lock()
            .attachments
            .iter()
            .find(|(unit, a)| unit == unit_id && a.id == id)
            .map(|(_, a)| a.clone()))
    }

    async fn list_journal(&self, unit_id: &str) -> fb_storage::Result<Vec<UnitRecord>> {
        self.check()?;
        Ok(self
            .lock()
            .records
            .iter()
            .filter(|r| r.unit_id == unit_id)
            .cloned()
            .collect())
    }

    async fn advance_unit(&self, id: &str, line_id: &str, actor: &str) -> fb_storage::Result<Move> {
        let before = self.lock().units.iter().find(|u| u.id == id).cloned();
        let outcome = self.change(
            id,
            |unit, st| {
                unit.place == Place::Factory
                    && unit.state == Some(UnitState::InProgress)
                    && unit.line_id != line_id
                    && st
                        .factories
                        .iter()
                        .any(|f| f.id == unit.factory_id && f.has_line(line_id))
            },
            |unit| {
                unit.line_id = line_id.to_owned();
                unit.node_id.clear();
                None
            },
        );
        if let (Ok(Move::Moved(unit)), Some(left)) = (&outcome, before) {
            let mut record = UnitRecord::about(unit, RecordKind::Moved, actor, "");
            record.from_line_id = left.line_id;
            record.from_state = Some(UnitState::InProgress);
            self.lock().records.push(record);
        }
        outcome
    }

    async fn transition_unit(
        &self,
        id: &str,
        actor: &str,
        next: UnitState,
        reason: &str,
    ) -> fb_storage::Result<Move> {
        let before = self.lock().units.iter().find(|u| u.id == id).cloned();
        let outcome = self.change(
            id,
            |unit, _| {
                unit.place == Place::Factory && unit.state.is_some_and(|s| s.can_become(next))
            },
            |unit| {
                unit.state = Some(next);
                unit.reason = reason.to_owned();
                None
            },
        );
        if let (Ok(Move::Moved(unit)), Some(left)) = (&outcome, before) {
            let mut record =
                UnitRecord::about(unit, RecordKind::of_transition(next), actor, reason);
            record.from_state = left.state;
            self.lock().records.push(record);
        }
        outcome
    }

    async fn note_unit(
        &self,
        id: &str,
        actor: &str,
        note: Note,
        text: &str,
    ) -> fb_storage::Result<Option<UnitRecord>> {
        self.check()?;
        let mut st = self.lock();
        let Some(unit) = st
            .units
            .iter()
            .find(|u| u.id == id && u.place == Place::Factory)
            .cloned()
        else {
            return Ok(None);
        };
        let record = UnitRecord::about(&unit, note.kind(), actor, text);
        st.records.push(record.clone());
        Ok(Some(record))
    }

    async fn meter_record(&self, record_id: &str, usage: Usage) -> fb_storage::Result<()> {
        self.check()?;
        let mut st = self.lock();
        let record = st
            .records
            .iter_mut()
            .find(|r| r.id == record_id)
            .ok_or(fb_storage::Error::NotFound("journal record"))?;
        record.usage = Some(usage);
        Ok(())
    }
}
