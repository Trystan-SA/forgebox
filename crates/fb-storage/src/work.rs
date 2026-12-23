use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Serialize, Serializer};

use crate::error::{Error, Result};
use crate::form::{Field, Form};
use crate::router::{Mode as RouterMode, Router};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Workbench,
    Factory,
}

impl Place {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Workbench => "workbench",
            Self::Factory => "factory",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        Ok(match raw {
            "workbench" => Self::Workbench,
            "factory" => Self::Factory,
            other => {
                return Err(Error::data("place", format!("unknown value {other:?}")));
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitState {
    InProgress,
    Waiting,
    Stalled,
    Rejected,
    Done,
}

impl UnitState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InProgress => "in_progress",
            Self::Waiting => "waiting",
            Self::Stalled => "stalled",
            Self::Rejected => "rejected",
            Self::Done => "done",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        Ok(match raw {
            "in_progress" => Self::InProgress,
            "waiting" => Self::Waiting,
            "stalled" => Self::Stalled,
            "rejected" => Self::Rejected,
            "done" => Self::Done,
            other => {
                return Err(Error::data(
                    "unit state",
                    format!("unknown value {other:?}"),
                ));
            }
        })
    }

    pub(crate) fn parse_stored(raw: &str) -> Result<Option<Self>> {
        if raw.is_empty() {
            Ok(None)
        } else {
            Self::parse(raw).map(Some)
        }
    }

    #[must_use]
    pub fn can_be_taken(self) -> bool {
        matches!(self, Self::Stalled | Self::Rejected | Self::Waiting)
    }

    #[must_use]
    pub fn can_be_rejected(self) -> bool {
        matches!(self, Self::InProgress)
    }

    #[must_use]
    pub fn can_become(self, next: Self) -> bool {
        matches!(
            (self, next),
            (
                Self::InProgress,
                Self::Waiting | Self::Stalled | Self::Rejected | Self::Done
            ) | (
                Self::Waiting,
                Self::InProgress | Self::Stalled | Self::Rejected
            ) | (Self::Stalled, Self::InProgress)
        )
    }

    #[must_use]
    pub fn sources_of(next: Self) -> Vec<Self> {
        [
            Self::InProgress,
            Self::Waiting,
            Self::Stalled,
            Self::Rejected,
            Self::Done,
        ]
        .into_iter()
        .filter(|from| from.can_become(next))
        .collect()
    }
}

pub const MAX_TITLE: usize = 80;

#[must_use]
pub fn title_of(request: &str) -> String {
    let first = request
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    if first.chars().count() <= MAX_TITLE {
        return first.to_owned();
    }
    let cut: String = first.chars().take(MAX_TITLE - 1).collect();
    format!("{}…", cut.trim_end())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Take,
    Send,
}

impl Direction {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Take => "take",
            Self::Send => "send",
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        Ok(match raw {
            "take" => Self::Take,
            "send" => Self::Send,
            other => {
                return Err(Error::data("direction", format!("unknown value {other:?}")));
            }
        })
    }
}

fn state_or_empty<S: Serializer>(
    state: &Option<UnitState>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    serializer.serialize_str(state.map_or("", UnitState::as_str))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unit {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub request: String,
    pub branch: String,
    pub place: Place,
    pub holder: String,
    pub factory_id: String,
    pub line_id: String,
    pub node_id: String,
    #[serde(serialize_with = "state_or_empty")]
    pub state: Option<UnitState>,
    pub reason: String,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Unit {
    #[must_use]
    pub fn on_workbench_of(&self, user_id: &str) -> bool {
        self.place == Place::Workbench && self.holder == user_id
    }

    #[must_use]
    pub fn visible_to(&self, user_id: &str) -> bool {
        self.place == Place::Factory || self.holder == user_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Handoff {
    pub id: String,
    pub unit_id: String,
    pub direction: Direction,
    pub user_id: String,
    pub at: DateTime<Utc>,
    pub factory_id: String,
    pub line_id: String,
    pub node_id: String,
    #[serde(serialize_with = "state_or_empty")]
    pub state: Option<UnitState>,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnitFilter {
    pub holder: String,
    pub project_id: Option<String>,
    pub place: Option<Place>,
    pub factory_id: Option<String>,
    pub search: Search,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Search {
    pub text: String,
    pub state: Option<UnitState>,
    pub since: Option<DateTime<Utc>>,
    pub newest_first: bool,
    pub limit: Option<i64>,
    pub offset: i64,
}

pub const MAX_PAGE: i64 = 100;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SearchError {
    #[error("state must be in_progress, waiting, stalled, rejected or done")]
    State,
    #[error("since must be an RFC 3339 time")]
    Since,
    #[error("newest_first must be true or false")]
    NewestFirst,
    #[error("limit must be between 1 and 100")]
    Limit,
    #[error("offset must be 0 or more")]
    Offset,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RawSearch<'a> {
    pub text: &'a str,
    pub state: &'a str,
    pub since: &'a str,
    pub newest_first: &'a str,
    pub limit: &'a str,
    pub offset: &'a str,
}

impl Search {
    pub fn parse(raw: RawSearch<'_>) -> std::result::Result<Self, SearchError> {
        let state = if raw.state.is_empty() {
            None
        } else {
            Some(UnitState::parse(raw.state).map_err(|_| SearchError::State)?)
        };
        let since = if raw.since.is_empty() {
            None
        } else {
            Some(
                DateTime::parse_from_rfc3339(raw.since)
                    .map_err(|_| SearchError::Since)?
                    .with_timezone(&Utc),
            )
        };
        let newest_first = match raw.newest_first {
            "" | "false" => false,
            "true" => true,
            _ => return Err(SearchError::NewestFirst),
        };
        let limit = if raw.limit.is_empty() {
            None
        } else {
            Some(
                raw.limit
                    .parse::<i64>()
                    .ok()
                    .filter(|n| (1..=MAX_PAGE).contains(n))
                    .ok_or(SearchError::Limit)?,
            )
        };
        let offset = if raw.offset.is_empty() {
            0
        } else {
            raw.offset
                .parse::<i64>()
                .ok()
                .filter(|n| *n >= 0)
                .ok_or(SearchError::Offset)?
        };
        Ok(Self {
            text: raw.text.to_owned(),
            state,
            since,
            newest_first,
            limit,
            offset,
        })
    }

    #[must_use]
    pub fn matches(&self, unit: &Unit) -> bool {
        let text = self.text.trim().to_lowercase();
        (text.is_empty()
            || unit.title.to_lowercase().contains(&text)
            || unit.request.to_lowercase().contains(&text))
            && self.state.is_none_or(|state| unit.state == Some(state))
            && self.since.is_none_or(|since| unit.created_at >= since)
    }

    #[must_use]
    pub fn like_pattern(&self) -> String {
        let text = self.text.trim();
        if text.is_empty() {
            return String::new();
        }
        let escaped = text
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        format!("%{escaped}%")
    }

    #[must_use]
    pub fn page(&self, mut units: Vec<Unit>) -> Vec<Unit> {
        units.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        if self.newest_first {
            units.reverse();
        }
        let offset = usize::try_from(self.offset.max(0)).unwrap_or(usize::MAX);
        let limit = self.limit.map_or(usize::MAX, |n| {
            usize::try_from(n.max(0)).unwrap_or(usize::MAX)
        });
        units.into_iter().skip(offset).take(limit).collect()
    }
}

impl UnitFilter {
    #[must_use]
    pub fn keeps(&self, unit: &Unit) -> bool {
        if !unit.visible_to(&self.holder) {
            return false;
        }
        if self
            .project_id
            .as_ref()
            .is_some_and(|id| &unit.project_id != id)
        {
            return false;
        }
        if self.place.is_some_and(|place| place != unit.place) {
            return false;
        }
        self.factory_id
            .as_ref()
            .is_none_or(|id| unit.place == Place::Factory && &unit.factory_id == id)
            && self.search.matches(unit)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edit {
    pub title: Option<String>,
    pub request: Option<String>,
    pub branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Move {
    Moved(Unit),
    Missing,
    Refused(Unit),
}

pub const MAX_COORDINATE: i32 = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    #[must_use]
    pub fn clamped(x: i32, y: i32) -> Self {
        Self {
            x: x.clamp(-MAX_COORDINATE, MAX_COORDINATE),
            y: y.clamp(-MAX_COORDINATE, MAX_COORDINATE),
        }
    }

    #[must_use]
    pub fn optional(x: Option<i32>, y: Option<i32>) -> Option<Self> {
        Some(Self::clamped(x?, y?))
    }
}

pub const MAX_LINE_NAME: usize = 60;
pub const MAX_LINE_BODY: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LineKind {
    Workflow,
    Script,
    Agent,
    Router,
}

impl LineKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Workflow => "workflow",
            Self::Script => "script",
            Self::Agent => "agent",
            Self::Router => "router",
        }
    }

    pub fn parse(raw: &str) -> std::result::Result<Self, LineError> {
        match raw {
            "workflow" => Ok(Self::Workflow),
            "script" => Ok(Self::Script),
            "agent" => Ok(Self::Agent),
            "router" => Ok(Self::Router),
            other => Err(LineError::UnknownKind(other.to_owned())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LineError {
    #[error("line kind must be workflow, script, agent or router (kind: unknown value {0:?})")]
    UnknownKind(String),
    #[error("line name is required")]
    NameMissing,
    #[error("line name must be at most 60 characters")]
    NameTooLong,
    #[error("line body must be at most 20000 characters")]
    BodyTooLong,
    #[error("an agent line needs a harness")]
    HarnessMissing,
    #[error("only an agent line names a harness or a model")]
    HarnessNotAllowed,
    #[error("harness must be claude_code, codex or gemini_cli (harness: unknown value {0:?})")]
    UnknownHarness(String),
    #[error("model {model:?} is not offered by {harness}")]
    UnknownModel {
        harness: &'static str,
        model: String,
    },
    #[error("a workflow line is built from an automation")]
    WorkflowNotCustom,
    #[error("a router line needs its router")]
    RouterMissing,
    #[error("only a router line has routes")]
    RouterNotAllowed,
    #[error("a json router reads the payload and has no instruction")]
    InstructionNotAllowed,
    #[error("{0}")]
    Router(#[from] crate::router::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Line {
    pub automation_id: String,
    pub name: String,
    pub kind: LineKind,
    pub body: String,
    pub harness: Option<Harness>,
    pub model: String,
    pub router: Option<Router>,
    pub at: Option<Point>,
    pub next: Vec<String>,
    pub skills: Vec<crate::skill::Ref>,
}

impl Line {
    #[must_use]
    pub fn runs(&self) -> bool {
        self.kind == LineKind::Agent && self.harness == Some(Harness::ClaudeCode)
    }

    pub fn workflow(id: &str, name: &str) -> Self {
        Self {
            automation_id: id.to_owned(),
            name: name.to_owned(),
            kind: LineKind::Workflow,
            body: String::new(),
            harness: None,
            model: String::new(),
            router: None,
            at: None,
            skills: Vec::new(),
            next: Vec::new(),
        }
    }

    pub fn custom(
        id: &str,
        kind: &str,
        name: &str,
        body: &str,
        harness: &str,
        model: &str,
    ) -> std::result::Result<Self, LineError> {
        let kind = LineKind::parse(kind)?;
        if kind == LineKind::Workflow {
            return Err(LineError::WorkflowNotCustom);
        }
        if kind == LineKind::Router {
            return Err(LineError::RouterMissing);
        }
        let name = name.trim();
        if name.is_empty() {
            return Err(LineError::NameMissing);
        }
        if name.chars().count() > MAX_LINE_NAME {
            return Err(LineError::NameTooLong);
        }
        if body.chars().count() > MAX_LINE_BODY {
            return Err(LineError::BodyTooLong);
        }
        let (harness, model) = (harness.trim(), model.trim());
        let chosen = match (kind, harness.is_empty()) {
            (LineKind::Agent, true) => return Err(LineError::HarnessMissing),
            (LineKind::Agent, false) => {
                let harness = Harness::parse(harness)?;
                harness.accepts(model)?;
                Some(harness)
            }
            _ if !harness.is_empty() || !model.is_empty() => {
                return Err(LineError::HarnessNotAllowed);
            }
            _ => None,
        };
        Ok(Self {
            automation_id: id.to_owned(),
            name: name.to_owned(),
            kind,
            body: body.to_owned(),
            harness: chosen,
            model: model.to_owned(),
            router: None,
            at: None,
            skills: Vec::new(),
            next: Vec::new(),
        })
    }

    pub fn routing(
        id: &str,
        name: &str,
        body: &str,
        harness: &str,
        model: &str,
        router: Router,
    ) -> std::result::Result<Self, LineError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(LineError::NameMissing);
        }
        if name.chars().count() > MAX_LINE_NAME {
            return Err(LineError::NameTooLong);
        }
        if body.chars().count() > MAX_LINE_BODY {
            return Err(LineError::BodyTooLong);
        }
        let (harness, model) = (harness.trim(), model.trim());
        let chosen = match router.mode {
            RouterMode::Agent => {
                if harness.is_empty() {
                    return Err(LineError::HarnessMissing);
                }
                let harness = Harness::parse(harness)?;
                harness.accepts(model)?;
                Some(harness)
            }
            RouterMode::Json => {
                if !harness.is_empty() || !model.is_empty() {
                    return Err(LineError::HarnessNotAllowed);
                }
                if !body.trim().is_empty() {
                    return Err(LineError::InstructionNotAllowed);
                }
                None
            }
        };
        Ok(Self {
            automation_id: id.to_owned(),
            name: name.to_owned(),
            kind: LineKind::Router,
            body: body.to_owned(),
            harness: chosen,
            model: model.to_owned(),
            router: Some(router),
            at: None,
            skills: Vec::new(),
            next: Vec::new(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Harness {
    ClaudeCode,
    Codex,
    GeminiCli,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Model {
    pub id: &'static str,
    pub label: &'static str,
    pub note: &'static str,
    pub cost: u8,
    pub intelligence: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HarnessInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub models: &'static [Model],
}

const CLAUDE_CODE_MODELS: &[Model] = &[
    Model {
        id: "claude-opus-5-5",
        label: "Opus 5.5",
        note: "Most capable. Long, difficult tasks and deep reasoning.",
        cost: 3,
        intelligence: 3,
    },
    Model {
        id: "claude-fable-5-2",
        label: "Fable 5.2",
        note: "Newest of the family. Complex coding and long agentic tasks.",
        cost: 3,
        intelligence: 3,
    },
    Model {
        id: "claude-sonnet-5-5",
        label: "Sonnet 5.5",
        note: "Balanced. Everyday coding at a good speed and cost.",
        cost: 2,
        intelligence: 2,
    },
    Model {
        id: "claude-haiku-5-5",
        label: "Haiku 5.5",
        note: "Fastest and cheapest. Simple, high-volume tasks.",
        cost: 1,
        intelligence: 1,
    },
];
const CODEX_MODELS: &[Model] = &[
    Model {
        id: "gpt-5-codex",
        label: "GPT-5 Codex",
        note: "Tuned for coding agents. Refactors, reviews and long edits.",
        cost: 2,
        intelligence: 3,
    },
    Model {
        id: "gpt-5",
        label: "GPT-5",
        note: "General reasoning. Mixed tasks beyond code.",
        cost: 2,
        intelligence: 3,
    },
];
const GEMINI_CLI_MODELS: &[Model] = &[
    Model {
        id: "gemini-2.5-pro",
        label: "Gemini 2.5 Pro",
        note: "Strong reasoning with a very long context. Large codebases.",
        cost: 2,
        intelligence: 3,
    },
    Model {
        id: "gemini-2.5-flash",
        label: "Gemini 2.5 Flash",
        note: "Fast and cheap. Quick edits and simple tasks.",
        cost: 1,
        intelligence: 2,
    },
];

impl Harness {
    pub const ALL: [Self; 3] = [Self::ClaudeCode, Self::Codex, Self::GeminiCli];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude_code",
            Self::Codex => "codex",
            Self::GeminiCli => "gemini_cli",
        }
    }

    pub fn parse(raw: &str) -> std::result::Result<Self, LineError> {
        Self::ALL
            .into_iter()
            .find(|h| h.as_str() == raw)
            .ok_or_else(|| LineError::UnknownHarness(raw.to_owned()))
    }

    pub const fn info(self) -> HarnessInfo {
        match self {
            Self::ClaudeCode => HarnessInfo {
                id: "claude_code",
                label: "Claude Code",
                models: CLAUDE_CODE_MODELS,
            },
            Self::Codex => HarnessInfo {
                id: "codex",
                label: "Codex",
                models: CODEX_MODELS,
            },
            Self::GeminiCli => HarnessInfo {
                id: "gemini_cli",
                label: "Gemini CLI",
                models: GEMINI_CLI_MODELS,
            },
        }
    }

    pub fn accepts(self, model: &str) -> std::result::Result<(), LineError> {
        if model.is_empty() || self.info().models.iter().any(|m| m.id == model) {
            return Ok(());
        }
        Err(LineError::UnknownModel {
            harness: self.as_str(),
            model: model.to_owned(),
        })
    }

    pub fn catalog() -> Vec<HarnessInfo> {
        Self::ALL.into_iter().map(Self::info).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Manual,
    Github,
    Linear,
    Notion,
    Sentry,
}

impl EntryKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Github => "github",
            Self::Linear => "linear",
            Self::Notion => "notion",
            Self::Sentry => "sentry",
        }
    }

    pub fn parse(raw: &str) -> std::result::Result<Self, EntryError> {
        Ok(match raw {
            "manual" => Self::Manual,
            "github" => Self::Github,
            "linear" => Self::Linear,
            "notion" => Self::Notion,
            "sentry" => Self::Sentry,
            other => return Err(EntryError::UnknownKind(other.to_owned())),
        })
    }
}

pub const MAX_ENTRY_NAME: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EntryError {
    #[error(
        "entry kind must be manual, github, linear, notion or sentry (kind: unknown value {0:?})"
    )]
    UnknownKind(String),
    #[error("entry name is required")]
    NameMissing,
    #[error("entry name must be at most 60 characters")]
    NameTooLong,
    #[error("only a manual entry has a form")]
    FormNotAllowed,
    #[error("an entry cannot be disconnected and fed by a line")]
    DetachedAndFed,
    #[error("{0}")]
    Form(#[from] crate::form::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub id: String,
    pub kind: EntryKind,
    pub name: String,
    pub line_id: String,
    pub detached: bool,
    pub form: Option<Form>,
    pub at: Option<Point>,
}

impl Entry {
    pub fn parse(
        id: &str,
        kind: &str,
        name: &str,
        line_id: &str,
    ) -> std::result::Result<Self, EntryError> {
        let kind = EntryKind::parse(kind)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(EntryError::NameMissing);
        }
        if name.chars().count() > MAX_ENTRY_NAME {
            return Err(EntryError::NameTooLong);
        }
        Ok(Self {
            id: id.to_owned(),
            kind,
            name: name.to_owned(),
            line_id: line_id.trim().to_owned(),
            detached: false,
            form: None,
            at: None,
        })
    }

    pub fn detach(mut self, detached: bool) -> std::result::Result<Self, EntryError> {
        if detached && !self.line_id.is_empty() {
            return Err(EntryError::DetachedAndFed);
        }
        self.detached = detached;
        Ok(self)
    }

    pub fn with_form(
        mut self,
        fields: Option<Vec<Field>>,
    ) -> std::result::Result<Self, EntryError> {
        let Some(fields) = fields else {
            return Ok(self);
        };
        if self.kind != EntryKind::Manual {
            return Err(EntryError::FormNotAllowed);
        }
        self.form = Some(Form::new(fields)?);
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitKind {
    Message,
    Merge,
    PullRequest,
}

impl ExitKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Message => "message",
            Self::Merge => "merge",
            Self::PullRequest => "pull_request",
        }
    }

    pub fn parse(raw: &str) -> std::result::Result<Self, ExitError> {
        Ok(match raw {
            "message" => Self::Message,
            "merge" => Self::Merge,
            "pull_request" => Self::PullRequest,
            other => return Err(ExitError::UnknownKind(other.to_owned())),
        })
    }
}

const MAX_EXIT_BODY: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExitError {
    #[error("exit kind must be message, merge or pull_request (kind: unknown value {0:?})")]
    UnknownKind(String),
    #[error("exit name is required")]
    NameMissing,
    #[error("exit name must be at most 60 characters")]
    NameTooLong,
    #[error("only a pull_request exit names a harness or a model")]
    AgentNotAllowed,
    #[error("only a pull_request exit has an instruction")]
    InstructionNotAllowed,
    #[error("exit instruction must be at most 20000 characters")]
    InstructionTooLong,
    #[error("an exit cannot be disconnected and fed by a line")]
    DetachedAndFed,
    #[error("exit feeds a line twice: {0}")]
    FedTwice(String),
    #[error("{0}")]
    Agent(#[from] LineError),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Exit {
    pub id: String,
    pub kind: ExitKind,
    pub name: String,
    pub line_ids: Vec<String>,
    pub detached: bool,
    pub harness: Option<Harness>,
    pub model: String,
    pub body: String,
    pub at: Option<Point>,
}

impl Exit {
    pub fn parse(
        id: &str,
        kind: &str,
        name: &str,
        line_ids: &[String],
    ) -> std::result::Result<Self, ExitError> {
        let kind = ExitKind::parse(kind)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(ExitError::NameMissing);
        }
        if name.chars().count() > MAX_ENTRY_NAME {
            return Err(ExitError::NameTooLong);
        }
        let mut fed: Vec<String> = Vec::with_capacity(line_ids.len());
        for line_id in line_ids
            .iter()
            .map(|id| id.trim())
            .filter(|id| !id.is_empty())
        {
            if fed.iter().any(|seen| seen == line_id) {
                return Err(ExitError::FedTwice(line_id.to_owned()));
            }
            fed.push(line_id.to_owned());
        }
        Ok(Self {
            id: id.to_owned(),
            kind,
            name: name.to_owned(),
            line_ids: fed,
            detached: false,
            harness: (kind == ExitKind::PullRequest).then_some(Harness::ClaudeCode),
            model: String::new(),
            body: String::new(),
            at: None,
        })
    }

    pub fn with_instruction(mut self, body: &str) -> std::result::Result<Self, ExitError> {
        let body = body.trim();
        if self.kind != ExitKind::PullRequest && !body.is_empty() {
            return Err(ExitError::InstructionNotAllowed);
        }
        if body.chars().count() > MAX_EXIT_BODY {
            return Err(ExitError::InstructionTooLong);
        }
        body.clone_into(&mut self.body);
        Ok(self)
    }

    pub fn detach(mut self, detached: bool) -> std::result::Result<Self, ExitError> {
        if detached && !self.line_ids.is_empty() {
            return Err(ExitError::DetachedAndFed);
        }
        self.detached = detached;
        Ok(self)
    }

    pub fn with_agent(
        mut self,
        harness: &str,
        model: &str,
    ) -> std::result::Result<Self, ExitError> {
        let (harness, model) = (harness.trim(), model.trim());
        if self.kind != ExitKind::PullRequest {
            if harness.is_empty() && model.is_empty() {
                return Ok(self);
            }
            return Err(ExitError::AgentNotAllowed);
        }
        let harness = if harness.is_empty() {
            Harness::ClaudeCode
        } else {
            Harness::parse(harness)?
        };
        harness.accepts(model)?;
        self.harness = Some(harness);
        model.clone_into(&mut self.model);
        Ok(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FeedError {
    #[error("entry feeds an unknown line: {0}")]
    EntryLine(String),
    #[error("exit feeds an unknown line: {0}")]
    ExitLine(String),
}

pub fn check_feeds(lines: &[Line], entries: &[Entry], exits: &[Exit]) -> Result<(), FeedError> {
    let known = |id: &str| lines.iter().any(|l| l.automation_id == id);
    if let Some(entry) = entries
        .iter()
        .find(|e| !e.line_id.is_empty() && !known(&e.line_id))
    {
        return Err(FeedError::EntryLine(entry.line_id.clone()));
    }
    if let Some(line_id) = exits.iter().flat_map(|e| &e.line_ids).find(|id| !known(id)) {
        return Err(FeedError::ExitLine(line_id.clone()));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Factory {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub entries: Vec<Entry>,
    pub exits: Vec<Exit>,
    pub lines: Vec<Line>,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Factory {
    #[must_use]
    pub fn line_fed_by(&self, entry: &Entry) -> Option<String> {
        if entry.detached {
            return None;
        }
        if !entry.line_id.is_empty() && self.has_line(&entry.line_id) {
            return Some(entry.line_id.clone());
        }
        self.lines.first().map(|line| line.automation_id.clone())
    }

    #[must_use]
    pub fn has_line(&self, automation_id: &str) -> bool {
        self.lines
            .iter()
            .any(|line| line.automation_id == automation_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Revision {
    Revised(Box<Factory>),
    Missing,
    InUse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    Removed,
    Missing,
    InUse,
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait UnitStore: Send + Sync {
    async fn create_unit(&self, unit: &Unit) -> Result<()>;

    async fn get_unit(&self, id: &str) -> Result<Option<Unit>>;

    async fn list_units(&self, filter: &UnitFilter) -> Result<Vec<Unit>>;

    async fn edit_unit(&self, id: &str, holder: &str, edit: &Edit) -> Result<Move>;

    async fn take_unit(&self, id: &str, user_id: &str) -> Result<Move>;

    async fn relaunch_unit(&self, id: &str, user_id: &str) -> Result<Move>;

    async fn replay_unit(&self, id: &str, user_id: &str, run_id: &str) -> Result<Move>;

    async fn continue_unit(&self, id: &str, user_id: &str) -> Result<Move>;

    async fn cancel_unit(&self, id: &str, user_id: &str) -> Result<Move>;

    async fn send_unit(
        &self,
        id: &str,
        user_id: &str,
        factory_id: &str,
        line_id: &str,
    ) -> Result<Move>;

    async fn reject_unit(&self, id: &str, user_id: &str, reason: &str) -> Result<Move>;

    async fn list_handoffs(&self, unit_id: &str) -> Result<Vec<Handoff>>;
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait FactoryStore: Send + Sync {
    async fn create_factory(&self, factory: &Factory) -> Result<()>;

    async fn get_factory(&self, id: &str) -> Result<Option<Factory>>;

    async fn list_factories<'a>(&self, project_id: Option<&'a str>) -> Result<Vec<Factory>>;

    async fn revise_factory(
        &self,
        id: &str,
        name: &str,
        entries: &[Entry],
        exits: &[Exit],
        lines: &[Line],
        at: DateTime<Utc>,
    ) -> Result<Revision>;

    async fn delete_factory(&self, id: &str) -> Result<Removal>;
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    fn unit(place: Place, holder: &str, factory_id: &str, state: Option<UnitState>) -> Unit {
        let at = DateTime::<Utc>::from_timestamp(1_700_000_000, 0).unwrap();
        Unit {
            id: "u1".into(),
            project_id: "p1".into(),
            title: "Fix checkout".into(),
            request: String::new(),
            branch: String::new(),
            place,
            holder: holder.into(),
            factory_id: factory_id.into(),
            line_id: String::new(),
            node_id: String::new(),
            state,
            reason: String::new(),
            created_by: "ana".into(),
            created_at: at,
            updated_at: at,
        }
    }

    #[rstest]
    #[case(Place::Workbench, "workbench")]
    #[case(Place::Factory, "factory")]
    fn place_round_trips(#[case] place: Place, #[case] raw: &str) {
        assert_eq!(place.as_str(), raw);
        assert_eq!(Place::parse(raw).unwrap(), place);
        assert_eq!(serde_json::to_value(place).unwrap(), json!(raw));
    }

    #[rstest]
    #[case(UnitState::InProgress, "in_progress", false, true)]
    #[case(UnitState::Waiting, "waiting", true, false)]
    #[case(UnitState::Stalled, "stalled", true, false)]
    #[case(UnitState::Rejected, "rejected", true, false)]
    #[case(UnitState::Done, "done", false, false)]
    fn state_round_trips_and_carries_the_move_rules(
        #[case] state: UnitState,
        #[case] raw: &str,
        #[case] taken: bool,
        #[case] rejected: bool,
    ) {
        assert_eq!(state.as_str(), raw);
        assert_eq!(UnitState::parse(raw).unwrap(), state);
        assert_eq!(UnitState::parse_stored(raw).unwrap(), Some(state));
        assert_eq!(serde_json::to_value(state).unwrap(), json!(raw));
        assert_eq!(state.can_be_taken(), taken);
        assert_eq!(state.can_be_rejected(), rejected);
    }

    #[rstest]
    #[case(Direction::Take, "take")]
    #[case(Direction::Send, "send")]
    fn direction_round_trips(#[case] direction: Direction, #[case] raw: &str) {
        assert_eq!(direction.as_str(), raw);
        assert_eq!(Direction::parse(raw).unwrap(), direction);
        assert_eq!(serde_json::to_value(direction).unwrap(), json!(raw));
    }

    #[test]
    fn unknown_values_are_rejected() {
        assert!(Place::parse("bench").is_err());
        assert!(UnitState::parse("running").is_err());
        assert!(UnitState::parse("").is_err());
        assert!(Direction::parse("give").is_err());
        assert_eq!(UnitState::parse_stored("").unwrap(), None);
    }

    #[test]
    fn a_unit_on_a_workbench_serializes_an_empty_state() {
        let value = serde_json::to_value(unit(Place::Workbench, "ana", "", None)).unwrap();
        assert_eq!(value["place"], "workbench");
        assert_eq!(value["project_id"], "p1");
        assert_eq!(value["state"], "");
        assert_eq!(value["holder"], "ana");
        let value =
            serde_json::to_value(unit(Place::Factory, "", "f1", Some(UnitState::InProgress)))
                .unwrap();
        assert_eq!(value["state"], "in_progress");
    }

    #[rstest]
    #[case(Place::Workbench, "ana", "ana", true, true)]
    #[case(Place::Workbench, "ana", "bob", false, false)]
    #[case(Place::Factory, "", "ana", false, true)]
    fn visibility_follows_the_place(
        #[case] place: Place,
        #[case] holder: &str,
        #[case] viewer: &str,
        #[case] on_workbench: bool,
        #[case] visible: bool,
    ) {
        let unit = unit(place, holder, "", None);
        assert_eq!(unit.on_workbench_of(viewer), on_workbench);
        assert_eq!(unit.visible_to(viewer), visible);
    }

    #[rstest]
    #[case(None, None, None, Place::Workbench, "ana", "", true)]
    #[case(None, None, None, Place::Workbench, "bob", "", false)]
    #[case(None, None, None, Place::Factory, "", "f1", true)]
    #[case(None, Some(Place::Workbench), None, Place::Factory, "", "f1", false)]
    #[case(None, Some(Place::Factory), None, Place::Workbench, "ana", "", false)]
    #[case(None, None, Some("f1"), Place::Factory, "", "f1", true)]
    #[case(None, None, Some("f1"), Place::Factory, "", "f2", false)]
    #[case(None, None, Some("f1"), Place::Workbench, "ana", "", false)]
    #[case(Some("p1"), None, None, Place::Workbench, "ana", "", true)]
    #[case(Some("p1"), None, None, Place::Factory, "", "f1", true)]
    #[case(Some("p2"), None, None, Place::Workbench, "ana", "", false)]
    #[case(Some("p2"), None, None, Place::Factory, "", "f1", false)]
    #[case(Some("p1"), None, None, Place::Workbench, "bob", "", false)]
    fn filter_keeps_the_callers_workbench_and_the_factories(
        #[case] project_id: Option<&str>,
        #[case] place: Option<Place>,
        #[case] factory_id: Option<&str>,
        #[case] unit_place: Place,
        #[case] holder: &str,
        #[case] unit_factory: &str,
        #[case] kept: bool,
    ) {
        let filter = UnitFilter {
            holder: "ana".into(),
            project_id: project_id.map(str::to_owned),
            place,
            factory_id: factory_id.map(str::to_owned),
            ..UnitFilter::default()
        };
        let unit = unit(unit_place, holder, unit_factory, None);
        assert_eq!(filter.keeps(&unit), kept);
    }

    fn searched(
        text: &str,
        state: Option<UnitState>,
        since: Option<i64>,
        (title, request): (&str, &str),
        unit_state: Option<UnitState>,
        created: i64,
    ) -> bool {
        let mut u = unit(Place::Factory, "ana", "f1", unit_state);
        u.title = title.into();
        u.request = request.into();
        u.created_at = DateTime::<Utc>::from_timestamp(created, 0).unwrap();
        let filter = UnitFilter {
            holder: "ana".into(),
            search: Search {
                text: text.into(),
                state,
                since: since.map(|t| DateTime::<Utc>::from_timestamp(t, 0).unwrap()),
                ..Search::default()
            },
            ..UnitFilter::default()
        };
        filter.keeps(&u)
    }

    #[rstest]
    #[case("", None, None, ("Fix", ""), None, 100, true)]
    #[case("CHECKOUT", None, None, ("Fix checkout", ""), None, 100, true)]
    #[case("cart", None, None, ("Fix", "Open the Cart page"), None, 100, true)]
    #[case("  cart ", None, None, ("Fix", "Open the Cart page"), None, 100, true)]
    #[case("login", None, None, ("Fix checkout", "Open the cart"), None, 100, false)]
    #[case(
        "",
        Some(UnitState::Done),
        None,
        ("Fix", ""),
        Some(UnitState::Done),
        100,
        true
    )]
    #[case(
        "",
        Some(UnitState::Done),
        None,
        ("Fix", ""),
        Some(UnitState::Stalled),
        100,
        false
    )]
    #[case("", Some(UnitState::Done), None, ("Fix", ""), None, 100, false)]
    #[case("", None, Some(100), ("Fix", ""), None, 100, true)]
    #[case("", None, Some(100), ("Fix", ""), None, 99, false)]
    #[case(
        "fix",
        Some(UnitState::Done),
        Some(50),
        ("Fix", ""),
        Some(UnitState::Done),
        60,
        true
    )]
    #[case(
        "fix",
        Some(UnitState::Done),
        Some(50),
        ("Fix", ""),
        Some(UnitState::Done),
        40,
        false
    )]
    fn a_search_keeps_the_units_that_match_every_criterion(
        #[case] text: &str,
        #[case] state: Option<UnitState>,
        #[case] since: Option<i64>,
        #[case] words: (&str, &str),
        #[case] unit_state: Option<UnitState>,
        #[case] created: i64,
        #[case] kept: bool,
    ) {
        assert_eq!(
            searched(text, state, since, words, unit_state, created),
            kept
        );
    }

    #[rstest]
    #[case("plain", "%plain%")]
    #[case("  padded ", "%padded%")]
    #[case("100%", "%100\\%%")]
    #[case("a_b", "%a\\_b%")]
    #[case("back\\slash", "%back\\\\slash%")]
    #[case("", "")]
    #[case("   ", "")]
    fn a_search_text_becomes_a_like_pattern(#[case] text: &str, #[case] pattern: &str) {
        let search = Search {
            text: text.into(),
            ..Search::default()
        };
        assert_eq!(search.like_pattern(), pattern);
    }

    fn numbered(ids: &[(&str, i64)]) -> Vec<Unit> {
        ids.iter()
            .map(|(id, at)| {
                let mut u = unit(Place::Factory, "ana", "f1", None);
                u.id = (*id).into();
                u.created_at = DateTime::<Utc>::from_timestamp(*at, 0).unwrap();
                u
            })
            .collect()
    }

    #[rstest]
    #[case(false, None, 0, &["a", "b", "c", "d"])]
    #[case(true, None, 0, &["d", "c", "b", "a"])]
    #[case(true, Some(2), 0, &["d", "c"])]
    #[case(true, Some(2), 2, &["b", "a"])]
    #[case(true, Some(2), 4, &[])]
    #[case(false, Some(1), 1, &["b"])]
    fn a_search_orders_and_pages_the_units(
        #[case] newest_first: bool,
        #[case] limit: Option<i64>,
        #[case] offset: i64,
        #[case] expected: &[&str],
    ) {
        let search = Search {
            newest_first,
            limit,
            offset,
            ..Search::default()
        };
        let units = numbered(&[("c", 30), ("a", 10), ("d", 40), ("b", 20)]);
        let ids: Vec<String> = search.page(units).into_iter().map(|u| u.id).collect();
        assert_eq!(ids, expected);
    }

    #[test]
    fn units_created_together_keep_a_stable_order_by_id() {
        let search = Search {
            newest_first: true,
            ..Search::default()
        };
        let units = numbered(&[("a", 10), ("b", 10), ("c", 10)]);
        let ids: Vec<String> = search.page(units).into_iter().map(|u| u.id).collect();
        assert_eq!(ids, ["c", "b", "a"]);
    }

    #[rstest]
    #[case(RawSearch::default(), Ok(Search::default()))]
    #[case(RawSearch { text: "dark", ..RawSearch::default() }, Ok(Search { text: "dark".into(), ..Search::default() }))]
    #[case(RawSearch { state: "done", ..RawSearch::default() }, Ok(Search { state: Some(UnitState::Done), ..Search::default() }))]
    #[case(RawSearch { newest_first: "true", limit: "100", offset: "0", ..RawSearch::default() }, Ok(Search { newest_first: true, limit: Some(100), ..Search::default() }))]
    #[case(RawSearch { newest_first: "false", limit: "1", offset: "7", ..RawSearch::default() }, Ok(Search { limit: Some(1), offset: 7, ..Search::default() }))]
    #[case(RawSearch { since: "2026-12-08T00:00:00Z", ..RawSearch::default() }, Ok(Search { since: DateTime::<Utc>::from_timestamp(1_796_688_000, 0), ..Search::default() }))]
    #[case(RawSearch { state: "finished", ..RawSearch::default() }, Err(SearchError::State))]
    #[case(RawSearch { since: "yesterday", ..RawSearch::default() }, Err(SearchError::Since))]
    #[case(RawSearch { newest_first: "maybe", ..RawSearch::default() }, Err(SearchError::NewestFirst))]
    #[case(RawSearch { limit: "0", ..RawSearch::default() }, Err(SearchError::Limit))]
    #[case(RawSearch { limit: "101", ..RawSearch::default() }, Err(SearchError::Limit))]
    #[case(RawSearch { limit: "many", ..RawSearch::default() }, Err(SearchError::Limit))]
    #[case(RawSearch { offset: "-1", ..RawSearch::default() }, Err(SearchError::Offset))]
    #[case(RawSearch { offset: "x", ..RawSearch::default() }, Err(SearchError::Offset))]
    fn a_search_is_read_from_text_and_refuses_what_it_cannot_read(
        #[case] raw: RawSearch<'_>,
        #[case] expected: std::result::Result<Search, SearchError>,
    ) {
        assert_eq!(Search::parse(raw), expected);
    }

    #[rstest]
    #[case("manual", EntryKind::Manual)]
    #[case("github", EntryKind::Github)]
    #[case("linear", EntryKind::Linear)]
    #[case("notion", EntryKind::Notion)]
    #[case("sentry", EntryKind::Sentry)]
    fn an_entry_kind_round_trips(#[case] raw: &str, #[case] kind: EntryKind) {
        assert_eq!(EntryKind::parse(raw), Ok(kind));
        assert_eq!(kind.as_str(), raw);
        assert_eq!(serde_json::to_value(kind).unwrap(), json!(raw));
    }

    #[rstest]
    #[case("")]
    #[case("Sentry")]
    #[case("jira")]
    fn an_unknown_entry_kind_is_refused(#[case] raw: &str) {
        assert_eq!(
            EntryKind::parse(raw),
            Err(EntryError::UnknownKind(raw.to_owned()))
        );
    }

    #[rstest]
    #[case("sentry", "  Sentry errors \n", Ok("Sentry errors"))]
    #[case("manual", "Product team", Ok("Product team"))]
    #[case("manual", "", Err(EntryError::NameMissing))]
    #[case("manual", " \t ", Err(EntryError::NameMissing))]
    #[case("jira", "Backlog", Err(EntryError::UnknownKind("jira".into())))]
    fn an_entry_is_built_from_a_known_kind_and_a_name(
        #[case] kind: &str,
        #[case] name: &str,
        #[case] expected: std::result::Result<&str, EntryError>,
    ) {
        let built = Entry::parse("e1", kind, name, "");
        assert_eq!(built.map(|e| e.name), expected.map(str::to_owned));
    }

    #[rstest]
    #[case("", "")]
    #[case("  a1 ", "a1")]
    fn an_entry_names_the_line_it_feeds_or_none(#[case] raw: &str, #[case] kept: &str) {
        let built = Entry::parse("e1", "manual", "Team", raw).unwrap();
        assert_eq!(built.line_id, kept);
    }

    #[rstest]
    #[case("script", "Lint", "make lint", "", "", true)]
    #[case(
        "agent",
        "Triage",
        "Sort the ticket",
        "claude_code",
        "claude-opus-5-5",
        true
    )]
    #[case("agent", "Triage", "", "codex", "", true)]
    #[case("agent", "Triage", "", "gemini_cli", "gemini-2.5-pro", true)]
    #[case("agent", "Triage", "", "", "", false)]
    #[case("agent", "Triage", "", "cursor", "", false)]
    #[case("agent", "Triage", "", "codex", "claude-opus-5-5", false)]
    #[case("script", "Lint", "x", "codex", "", false)]
    #[case("script", "Lint", "x", "", "gpt-5", false)]
    #[case("script", " ", "x", "", "", false)]
    #[case("workflow", "Review", "", "", "", false)]
    #[case("shell", "Lint", "", "", "", false)]
    fn a_custom_line_follows_its_kind(
        #[case] kind: &str,
        #[case] name: &str,
        #[case] body: &str,
        #[case] harness: &str,
        #[case] model: &str,
        #[case] valid: bool,
    ) {
        assert_eq!(
            Line::custom("l1", kind, name, body, harness, model).is_ok(),
            valid
        );
    }

    #[test]
    fn every_model_says_what_it_is_good_at() {
        for harness in Harness::ALL {
            for model in harness.info().models {
                assert!(!model.note.is_empty(), "{}", model.id);
                assert!(model.note.chars().count() <= 80, "{}", model.id);
            }
        }
    }

    #[test]
    fn every_harness_offers_models_and_round_trips_its_name() {
        for harness in Harness::ALL {
            assert_eq!(Harness::parse(harness.as_str()), Ok(harness));
            assert!(!harness.info().models.is_empty());
            assert_eq!(harness.info().id, harness.as_str());
        }
        assert_eq!(Harness::catalog().len(), Harness::ALL.len());
    }

    #[rstest]
    #[case(60, 20_000, true)]
    #[case(61, 0, false)]
    #[case(1, 20_001, false)]
    fn a_custom_line_has_limits(#[case] name: usize, #[case] body: usize, #[case] valid: bool) {
        let built = Line::custom("l1", "script", &"n".repeat(name), &"b".repeat(body), "", "");
        assert_eq!(built.is_ok(), valid);
    }

    #[rstest]
    #[case(Some(10), Some(-20), Some((10, -20)))]
    #[case(Some(500_000), Some(-500_000), Some((100_000, -100_000)))]
    #[case(Some(1), None, None)]
    #[case(None, None, None)]
    fn a_position_needs_both_coordinates_and_stays_in_bounds(
        #[case] x: Option<i32>,
        #[case] y: Option<i32>,
        #[case] expected: Option<(i32, i32)>,
    ) {
        assert_eq!(Point::optional(x, y).map(|p| (p.x, p.y)), expected);
    }

    #[rstest]
    #[case(60, true)]
    #[case(61, false)]
    fn an_entry_name_is_at_most_sixty_characters(#[case] length: usize, #[case] accepted: bool) {
        let built = Entry::parse("e1", "manual", &"é".repeat(length), "");
        assert_eq!(built.is_ok(), accepted);
        if !accepted {
            assert_eq!(built, Err(EntryError::NameTooLong));
        }
    }

    #[rstest]
    #[case("message", ExitKind::Message)]
    #[case("merge", ExitKind::Merge)]
    #[case("pull_request", ExitKind::PullRequest)]
    fn an_exit_kind_round_trips(#[case] raw: &str, #[case] kind: ExitKind) {
        assert_eq!(ExitKind::parse(raw), Ok(kind));
        assert_eq!(kind.as_str(), raw);
        assert_eq!(serde_json::to_value(kind).unwrap(), json!(raw));
    }

    #[rstest]
    #[case("pull_request", "  Open a PR ", Ok("Open a PR"))]
    #[case("merge", "", Err(ExitError::NameMissing))]
    #[case("merge", "  ", Err(ExitError::NameMissing))]
    #[case("deploy", "Ship", Err(ExitError::UnknownKind("deploy".into())))]
    #[case("message", &"é".repeat(61), Err(ExitError::NameTooLong))]
    fn an_exit_is_built_from_a_known_kind_and_a_name(
        #[case] kind: &str,
        #[case] name: &str,
        #[case] expected: std::result::Result<&str, ExitError>,
    ) {
        let built = Exit::parse("x1", kind, name, &[]);
        assert_eq!(built.map(|e| e.name), expected.map(str::to_owned));
    }

    #[rstest]
    #[case("pull_request", " Reject without tests ".to_owned(), Ok("Reject without tests".to_owned()))]
    #[case("merge", " ".to_owned(), Ok(String::new()))]
    #[case("merge", "x".to_owned(), Err(ExitError::InstructionNotAllowed))]
    #[case("pull_request", "é".repeat(20_001), Err(ExitError::InstructionTooLong))]
    fn only_a_pull_request_exit_has_an_instruction(
        #[case] kind: &str,
        #[case] body: String,
        #[case] expected: std::result::Result<String, ExitError>,
    ) {
        let built = Exit::parse("x1", kind, "Out", &[])
            .and_then(|exit| exit.with_instruction(&body))
            .map(|exit| exit.body);
        assert_eq!(built, expected);
    }

    #[rstest]
    #[case("pull_request", "", "", Ok((Some(Harness::ClaudeCode), "")))]
    #[case("pull_request", "codex", "gpt-5", Ok((Some(Harness::Codex), "gpt-5")))]
    #[case("pull_request", " gemini_cli ", " ", Ok((Some(Harness::GeminiCli), "")))]
    #[case("pull_request", "", "claude-opus-5-5", Ok((Some(Harness::ClaudeCode), "claude-opus-5-5")))]
    #[case("merge", "", "", Ok((None, "")))]
    #[case("message", "codex", "", Err(ExitError::AgentNotAllowed))]
    #[case("merge", "", "gpt-5", Err(ExitError::AgentNotAllowed))]
    #[case("pull_request", "vim", "", Err(ExitError::Agent(LineError::UnknownHarness("vim".into()))))]
    #[case("pull_request", "codex", "claude-opus-5-5", Err(ExitError::Agent(LineError::UnknownModel { harness: "codex", model: "claude-opus-5-5".into() })))]
    fn only_a_pull_request_exit_is_run_by_a_harness_and_a_model(
        #[case] kind: &str,
        #[case] harness: &str,
        #[case] model: &str,
        #[case] expected: std::result::Result<(Option<Harness>, &str), ExitError>,
    ) {
        let built = Exit::parse("x1", kind, "Out", &[])
            .and_then(|exit| exit.with_agent(harness, model))
            .map(|e| (e.harness, e.model));
        assert_eq!(built, expected.map(|(h, m)| (h, m.to_owned())));
    }

    #[rstest]
    #[case("", true, true)]
    #[case("a1", false, true)]
    #[case("", false, true)]
    #[case("a1", true, false)]
    fn an_entry_or_exit_is_disconnected_only_when_no_line_feeds_it(
        #[case] line_id: &str,
        #[case] detached: bool,
        #[case] allowed: bool,
    ) {
        let lines: Vec<String> = Some(line_id)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .into_iter()
            .collect();
        let entry = Entry::parse("e1", "manual", "Team", line_id).and_then(|e| e.detach(detached));
        let exit = Exit::parse("x1", "merge", "Merge", &lines).and_then(|e| e.detach(detached));
        assert_eq!(entry.map(|e| e.detached).is_ok(), allowed);
        assert_eq!(exit.map(|e| e.detached).is_ok(), allowed);
    }

    #[rstest]
    #[case(&[], Ok(vec![]))]
    #[case(&["a1"], Ok(vec!["a1"]))]
    #[case(&["a1", "a2"], Ok(vec!["a1", "a2"]))]
    #[case(&[" a1 ", "", "a2"], Ok(vec!["a1", "a2"]))]
    #[case(&["a1", "a2", "a1"], Err(ExitError::FedTwice("a1".into())))]
    #[case(&["a1", " a1"], Err(ExitError::FedTwice("a1".into())))]
    fn an_exit_is_fed_by_each_line_once(
        #[case] given: &[&str],
        #[case] expected: Result<Vec<&str>, ExitError>,
    ) {
        let given: Vec<String> = given.iter().map(|id| (*id).to_owned()).collect();
        let built = Exit::parse("x1", "merge", "Done", &given).map(|e| e.line_ids);
        let expected = expected.map(|ids| ids.into_iter().map(str::to_owned).collect::<Vec<_>>());
        assert_eq!(built, expected);
    }

    #[test]
    fn an_exit_fed_by_several_lines_cannot_be_disconnected() {
        let exit = Exit::parse("x1", "merge", "Done", &["a1".to_owned(), "a2".to_owned()]).unwrap();
        assert_eq!(exit.detach(true), Err(ExitError::DetachedAndFed));
    }

    #[rstest]
    #[case("", &[], Ok(()))]
    #[case("l1", &["l1"], Ok(()))]
    #[case("l1", &["l1", "l2"], Ok(()))]
    #[case("ghost", &[], Err(FeedError::EntryLine("ghost".into())))]
    #[case("", &["ghost"], Err(FeedError::ExitLine("ghost".into())))]
    #[case("", &["l1", "ghost"], Err(FeedError::ExitLine("ghost".into())))]
    fn entries_and_exits_feed_known_lines_only(
        #[case] entry_line: &str,
        #[case] exit_lines: &[&str],
        #[case] expected: Result<(), FeedError>,
    ) {
        let lines = [
            Line::custom("l1", "script", "Lint", "make lint", "", "").unwrap(),
            Line::custom("l2", "script", "Fix", "make fix", "", "").unwrap(),
        ];
        let exit_lines: Vec<String> = exit_lines.iter().map(|id| (*id).to_owned()).collect();
        let entries = [Entry::parse("e1", "manual", "Team", entry_line).unwrap()];
        let exits = [Exit::parse("x1", "merge", "Done", &exit_lines).unwrap()];
        assert_eq!(check_feeds(&lines, &entries, &exits), expected);
    }

    #[test]
    fn the_message_of_an_unknown_exit_line_names_the_line() {
        assert_eq!(
            FeedError::ExitLine("ghost".into()).to_string(),
            "exit feeds an unknown line: ghost"
        );
    }

    #[test]
    fn every_model_is_rated_from_one_to_three_for_cost_and_intelligence() {
        for info in Harness::catalog() {
            assert!(!info.models.is_empty(), "{}", info.id);
            for model in info.models {
                assert!((1..=3).contains(&model.cost), "{} cost", model.id);
                assert!(
                    (1..=3).contains(&model.intelligence),
                    "{} intelligence",
                    model.id
                );
            }
        }
    }

    #[test]
    fn a_cheaper_model_of_a_harness_is_never_the_smarter_one() {
        for info in Harness::catalog() {
            for a in info.models {
                for b in info.models {
                    assert!(
                        !(a.cost < b.cost && a.intelligence > b.intelligence),
                        "{} is cheaper and smarter than {}",
                        a.id,
                        b.id
                    );
                }
            }
        }
    }

    #[test]
    fn a_factory_knows_its_lines() {
        let at = DateTime::<Utc>::from_timestamp(1_700_000_000, 0).unwrap();
        let factory = Factory {
            id: "f1".into(),
            project_id: "p1".into(),
            name: "Product".into(),
            entries: vec![],
            exits: vec![],
            lines: vec![Line {
                at: None,
                kind: LineKind::Workflow,
                body: String::new(),
                harness: None,
                model: String::new(),
                router: None,
                automation_id: "a1".into(),
                name: "Review".into(),
                skills: vec![],
                next: Vec::new(),
            }],
            created_by: "ana".into(),
            created_at: at,
            updated_at: at,
        };
        assert!(factory.has_line("a1"));
        assert!(!factory.has_line("a2"));
    }

    #[rstest]
    #[case(UnitState::InProgress, UnitState::Waiting, true)]
    #[case(UnitState::InProgress, UnitState::Stalled, true)]
    #[case(UnitState::InProgress, UnitState::Rejected, true)]
    #[case(UnitState::InProgress, UnitState::Done, true)]
    #[case(UnitState::InProgress, UnitState::InProgress, false)]
    #[case(UnitState::Waiting, UnitState::InProgress, true)]
    #[case(UnitState::Waiting, UnitState::Stalled, true)]
    #[case(UnitState::Waiting, UnitState::Rejected, true)]
    #[case(UnitState::Waiting, UnitState::Done, false)]
    #[case(UnitState::Stalled, UnitState::InProgress, true)]
    #[case(UnitState::Stalled, UnitState::Done, false)]
    #[case(UnitState::Rejected, UnitState::InProgress, false)]
    #[case(UnitState::Done, UnitState::InProgress, false)]
    fn a_state_follows_the_rules_of_change(
        #[case] from: UnitState,
        #[case] to: UnitState,
        #[case] allowed: bool,
    ) {
        assert_eq!(from.can_become(to), allowed);
        assert_eq!(UnitState::sources_of(to).contains(&from), allowed);
    }

    #[rstest]
    #[case("Fix the login\nIt fails on Safari", "Fix the login")]
    #[case("\n  \n  Spaced out  \nrest", "Spaced out")]
    #[case("", "")]
    #[case(&"é".repeat(80), &"é".repeat(80))]
    #[case(&"é".repeat(81), &format!("{}…", "é".repeat(79)))]
    fn a_title_is_the_first_line_of_the_request(#[case] request: &str, #[case] title: &str) {
        assert_eq!(title_of(request), title);
    }

    #[test]
    fn an_entry_feeds_its_line_or_the_first_one() {
        let at = DateTime::<Utc>::from_timestamp(1_700_000_000, 0).unwrap();
        let line = |id: &str| Line::workflow(id, id);
        let entry = |line_id: &str| Entry {
            id: "e1".into(),
            kind: EntryKind::Manual,
            name: "Team".into(),
            line_id: line_id.into(),
            detached: false,
            form: None,
            at: None,
        };
        let mut factory = Factory {
            id: "f1".into(),
            project_id: "p1".into(),
            name: "F".into(),
            entries: vec![],
            exits: vec![],
            lines: vec![line("a1"), line("a2")],
            created_by: "u".into(),
            created_at: at,
            updated_at: at,
        };
        assert_eq!(factory.line_fed_by(&entry("a2")), Some("a2".into()));
        assert_eq!(factory.line_fed_by(&entry("")), Some("a1".into()));
        assert_eq!(factory.line_fed_by(&entry("gone")), Some("a1".into()));
        factory.lines.clear();
        assert_eq!(factory.line_fed_by(&entry("a2")), None);
        let detached = Entry {
            detached: true,
            ..entry("")
        };
        assert_eq!(factory.line_fed_by(&detached), None);
    }

    fn router(mode: &str) -> Router {
        let route = crate::router::Route {
            name: "bug".into(),
            when: if mode == "agent" {
                "it is a bug".into()
            } else {
                String::new()
            },
            condition: (mode == "json").then(|| crate::router::Condition {
                path: "kind".into(),
                op: crate::router::Op::Equals,
                value: "bug".into(),
            }),
            to: vec!["a2".into()],
            keep: Vec::new(),
        };
        Router::new(mode, vec![route], vec![]).unwrap()
    }

    #[rstest]
    #[case("json", "", "", "", None)]
    #[case("agent", "Sort the ticket", "codex", "gpt-5", None)]
    #[case("agent", "", "claude_code", "", None)]
    #[case("json", "", "codex", "", Some(LineError::HarnessNotAllowed))]
    #[case("json", "", "", "gpt-5", Some(LineError::HarnessNotAllowed))]
    #[case("json", "a note", "", "", Some(LineError::InstructionNotAllowed))]
    #[case("agent", "x", "", "", Some(LineError::HarnessMissing))]
    #[case("agent", "x", "cursor", "", Some(LineError::UnknownHarness("cursor".into())))]
    fn a_router_line_follows_its_mode(
        #[case] mode: &str,
        #[case] body: &str,
        #[case] harness: &str,
        #[case] model: &str,
        #[case] error: Option<LineError>,
    ) {
        let line = Line::routing("r1", " Triage ", body, harness, model, router(mode));
        match error {
            Some(error) => assert_eq!(line.unwrap_err(), error),
            None => {
                let line = line.unwrap();
                assert_eq!(line.kind, LineKind::Router);
                assert_eq!(line.name, "Triage");
                assert_eq!(line.router.unwrap().mode.as_str(), mode);
                assert_eq!(line.harness.map(Harness::as_str).unwrap_or(""), harness);
            }
        }
    }

    #[test]
    fn a_router_line_is_named_and_a_custom_line_cannot_be_a_router() {
        assert_eq!(
            Line::routing("r1", " ", "", "", "", router("json")).unwrap_err(),
            LineError::NameMissing
        );
        assert_eq!(
            Line::routing("r1", &"n".repeat(61), "", "", "", router("json")).unwrap_err(),
            LineError::NameTooLong
        );
        assert_eq!(
            Line::custom("r1", "router", "Triage", "", "", "").unwrap_err(),
            LineError::RouterMissing
        );
        assert_eq!(LineKind::parse("router").unwrap(), LineKind::Router);
    }
}
