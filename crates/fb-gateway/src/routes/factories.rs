use std::collections::{HashMap, HashSet};

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::Utc;
use fb_storage::{
    Entry, Exit, Factory, Field, Harness, Line, LineError, LineKind, Point, Removal, Revision,
    Route, Router, check_feeds, check_links,
};
use serde::Deserialize;

use super::{projects, status_body};
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::state::{AppState, SignedIn};

const NOT_FOUND: &str = "factory not found";

#[derive(Debug, Default, Deserialize)]
pub(super) struct ListQuery {
    #[serde(default)]
    project_id: String,
}

pub(super) async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> ApiResult {
    let project_id = Some(query.project_id.as_str()).filter(|id| !id.is_empty());
    match state.deps.work.list_factories(project_id).await {
        Ok(factories) => Ok(json_response(StatusCode::OK, &factories)),
        Err(err) => Err(ApiError::internal("failed to list factories", &err)),
    }
}

#[derive(Debug, Default, Deserialize)]
struct Create {
    #[serde(default, deserialize_with = "nullable")]
    project_id: String,
    #[serde(default, deserialize_with = "nullable")]
    name: String,
    #[serde(default, deserialize_with = "nullable")]
    entries: Vec<EntryBody>,
    #[serde(default, deserialize_with = "nullable")]
    exits: Vec<EntryBody>,
    #[serde(default, deserialize_with = "nullable")]
    lines: Vec<LineBody>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum LineBody {
    Id(String),
    Spec(Box<LineSpec>),
}

#[derive(Debug, Default, Deserialize)]
struct LineSpec {
    #[serde(default, deserialize_with = "nullable")]
    id: String,
    #[serde(default, deserialize_with = "nullable")]
    kind: String,
    #[serde(default, deserialize_with = "nullable")]
    name: String,
    #[serde(default, deserialize_with = "nullable")]
    body: String,
    #[serde(default, deserialize_with = "nullable")]
    harness: String,
    #[serde(default, deserialize_with = "nullable")]
    model: String,
    #[serde(default)]
    router: Option<RouterSpec>,
    #[serde(default)]
    x: Option<i32>,
    #[serde(default)]
    y: Option<i32>,
    #[serde(default, deserialize_with = "nullable")]
    next: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RouterSpec {
    #[serde(default, deserialize_with = "nullable")]
    mode: String,
    #[serde(default, deserialize_with = "nullable")]
    routes: Vec<Route>,
    #[serde(default, deserialize_with = "nullable")]
    otherwise: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct EntryBody {
    #[serde(default)]
    detached: bool,
    #[serde(default)]
    form: Option<Vec<Field>>,
    #[serde(default, deserialize_with = "nullable")]
    harness: String,
    #[serde(default, deserialize_with = "nullable")]
    model: String,
    #[serde(default, deserialize_with = "nullable")]
    body: String,
    #[serde(default, deserialize_with = "nullable")]
    id: String,
    #[serde(default, deserialize_with = "nullable")]
    line_id: String,
    #[serde(default)]
    line_ids: Option<Vec<String>>,
    #[serde(default, deserialize_with = "nullable")]
    kind: String,
    #[serde(default, deserialize_with = "nullable")]
    name: String,
    #[serde(default)]
    x: Option<i32>,
    #[serde(default)]
    y: Option<i32>,
}

fn entries(
    bodies: &[EntryBody],
    renamed: &HashMap<String, String>,
    owned: &HashSet<String>,
) -> Result<Vec<Entry>, ApiError> {
    let mut seen = HashSet::new();
    let mut entries = Vec::with_capacity(bodies.len());
    for body in bodies {
        let id = match body.id.trim() {
            "" => uuid::Uuid::new_v4().to_string(),
            given if owned.contains(given) => given.to_owned(),
            given => {
                return Err(ApiError::bad_request(format!(
                    "entry is not in this factory: {given}"
                )));
            }
        };
        if !seen.insert(id.clone()) {
            return Err(ApiError::bad_request(format!("entry listed twice: {id}")));
        }
        if !body.harness.trim().is_empty() || !body.model.trim().is_empty() {
            return Err(ApiError::bad_request(
                "only a pull_request exit names a harness or a model",
            ));
        }
        if !body.body.trim().is_empty() {
            return Err(ApiError::bad_request(
                "only a pull_request exit has an instruction",
            ));
        }
        let line_id = renamed.get(&body.line_id).unwrap_or(&body.line_id);
        let mut entry = Entry::parse(&id, &body.kind, &body.name, line_id)
            .and_then(|entry| entry.with_form(body.form.clone()))
            .and_then(|entry| entry.detach(body.detached))
            .map_err(|err| ApiError::bad_request(err.to_string()))?;
        entry.at = Point::optional(body.x, body.y);
        entries.push(entry);
    }
    Ok(entries)
}

fn exits(
    bodies: &[EntryBody],
    renamed: &HashMap<String, String>,
    owned: &HashSet<String>,
) -> Result<Vec<Exit>, ApiError> {
    let mut seen = HashSet::new();
    let mut exits = Vec::with_capacity(bodies.len());
    for body in bodies {
        let id = match body.id.trim() {
            "" => uuid::Uuid::new_v4().to_string(),
            given if owned.contains(given) => given.to_owned(),
            given => {
                return Err(ApiError::bad_request(format!(
                    "exit is not in this factory: {given}"
                )));
            }
        };
        if !seen.insert(id.clone()) {
            return Err(ApiError::bad_request(format!("exit listed twice: {id}")));
        }
        let given = match &body.line_ids {
            Some(line_ids) => line_ids.clone(),
            None => vec![body.line_id.clone()],
        };
        let line_ids: Vec<String> = given
            .iter()
            .map(|line_id| renamed.get(line_id).unwrap_or(line_id).clone())
            .collect();
        let mut exit = Exit::parse(&id, &body.kind, &body.name, &line_ids)
            .and_then(|exit| exit.with_agent(&body.harness, &body.model))
            .and_then(|exit| exit.with_instruction(&body.body))
            .and_then(|exit| exit.detach(body.detached))
            .map_err(|err| ApiError::bad_request(err.to_string()))?;
        exit.at = Point::optional(body.x, body.y);
        exits.push(exit);
    }
    Ok(exits)
}

async fn lines(
    state: &AppState,
    bodies: &[LineBody],
) -> Result<(Vec<Line>, HashMap<String, String>), ApiError> {
    let mut seen = HashSet::new();
    let mut renamed = HashMap::new();
    let mut lines = Vec::with_capacity(bodies.len());
    for body in bodies {
        let spec = match body {
            LineBody::Id(id) => LineSpec {
                id: id.clone(),
                kind: LineKind::Workflow.as_str().to_owned(),
                ..LineSpec::default()
            },
            LineBody::Spec(spec) => LineSpec {
                id: spec.id.clone(),
                kind: if spec.kind.is_empty() {
                    LineKind::Workflow.as_str().to_owned()
                } else {
                    spec.kind.clone()
                },
                name: spec.name.clone(),
                body: spec.body.clone(),
                harness: spec.harness.clone(),
                model: spec.model.clone(),
                router: spec.router.as_ref().map(|r| RouterSpec {
                    mode: r.mode.clone(),
                    routes: r.routes.clone(),
                    otherwise: r.otherwise.clone(),
                }),
                x: spec.x,
                y: spec.y,
                next: spec.next.clone(),
            },
        };
        let mut line = if spec.kind == LineKind::Workflow.as_str() {
            workflow(state, &spec.id).await?
        } else {
            if spec.id.is_empty() {
                return Err(ApiError::bad_request("a line needs an id"));
            }
            let id = if spec.id.starts_with("new:") {
                let fresh = uuid::Uuid::new_v4().to_string();
                renamed.insert(spec.id.clone(), fresh.clone());
                fresh
            } else {
                spec.id.clone()
            };
            custom(&id, &spec)?
        };
        line.at = Point::optional(spec.x, spec.y);
        line.next = spec.next.clone();
        if !seen.insert(line.automation_id.clone()) {
            let noun = if line.kind == LineKind::Workflow {
                "automation"
            } else {
                "line"
            };
            return Err(ApiError::bad_request(format!(
                "{noun} listed twice: {}",
                line.automation_id
            )));
        }
        lines.push(line);
    }
    check_routes(&mut lines, &renamed)?;
    retarget_links(&mut lines, &renamed);
    check_links(&lines).map_err(|err| ApiError::bad_request(err.to_string()))?;
    Ok((lines, renamed))
}

fn custom(id: &str, spec: &LineSpec) -> Result<Line, ApiError> {
    let bad = |err: LineError| ApiError::bad_request(err.to_string());
    if spec.kind != LineKind::Router.as_str() {
        if spec.router.is_some() {
            return Err(bad(LineError::RouterNotAllowed));
        }
        return Line::custom(
            id,
            &spec.kind,
            &spec.name,
            &spec.body,
            &spec.harness,
            &spec.model,
        )
        .map_err(bad);
    }
    let raw = spec
        .router
        .as_ref()
        .ok_or_else(|| bad(LineError::RouterMissing))?;
    let router = Router::new(&raw.mode, raw.routes.clone(), raw.otherwise.clone())
        .map_err(|err| bad(err.into()))?;
    Line::routing(
        id,
        &spec.name,
        &spec.body,
        &spec.harness,
        &spec.model,
        router,
    )
    .map_err(bad)
}

fn retarget_links(lines: &mut [Line], renamed: &HashMap<String, String>) {
    for line in lines.iter_mut() {
        for target in &mut line.next {
            if let Some(fresh) = renamed.get(target) {
                fresh.clone_into(target);
            }
        }
    }
}

fn check_routes(lines: &mut [Line], renamed: &HashMap<String, String>) -> Result<(), ApiError> {
    let known: HashSet<String> = lines.iter().map(|l| l.automation_id.clone()).collect();
    for line in lines.iter_mut() {
        let id = line.automation_id.clone();
        let Some(router) = line.router.as_mut() else {
            continue;
        };
        router.retarget(|target| renamed.get(target).cloned());
        for target in router.targets() {
            if target == id {
                return Err(ApiError::bad_request(format!(
                    "a router cannot send to itself: {id}"
                )));
            }
            if !known.contains(target) {
                return Err(ApiError::bad_request(format!(
                    "route sends to an unknown node: {target}"
                )));
            }
        }
    }
    Ok(())
}

async fn workflow(state: &AppState, id: &str) -> Result<Line, ApiError> {
    match state.deps.store.get_automation(id).await {
        Ok(automation) => Ok(Line::workflow(&automation.id, &automation.name)),
        Err(fb_sdk::Error::NotFound(_)) => {
            Err(ApiError::bad_request(format!("unknown automation: {id}")))
        }
        Err(err) => Err(ApiError::internal(
            format!("failed to get automation {id}"),
            &err,
        )),
    }
}

pub(super) async fn harnesses() -> ApiResult {
    Ok(json_response(StatusCode::OK, &Harness::catalog()))
}

pub(super) async fn create(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    body: Bytes,
) -> ApiResult {
    let req: Create = decode_body(&body)?;
    if req.name.trim().is_empty() {
        return Err(ApiError::bad_request("name is required"));
    }
    let project = projects::known(&state, &req.project_id).await?;
    let (lines, renamed) = lines(&state, &req.lines).await?;
    let none = HashSet::new();
    let entries = entries(&req.entries, &renamed, &none)?;
    let exits = exits(&req.exits, &renamed, &none)?;
    check_feeds(&lines, &entries, &exits).map_err(|err| ApiError::bad_request(err.to_string()))?;
    let now = Utc::now();
    let factory = Factory {
        id: uuid::Uuid::new_v4().to_string(),
        project_id: project.id,
        name: req.name,
        entries,
        exits,
        lines,
        created_by: caller.user_id,
        created_at: now,
        updated_at: now,
    };
    if let Err(err) = state.deps.work.create_factory(&factory).await {
        return Err(ApiError::internal("failed to create factory", &err));
    }
    Ok(json_response(StatusCode::CREATED, &factory))
}

#[derive(Debug, Default, Deserialize)]
struct Revise {
    #[serde(default, deserialize_with = "nullable")]
    name: String,
    #[serde(default, deserialize_with = "nullable")]
    entries: Vec<EntryBody>,
    #[serde(default, deserialize_with = "nullable")]
    exits: Vec<EntryBody>,
    #[serde(default, deserialize_with = "nullable")]
    lines: Vec<LineBody>,
}

pub(super) async fn revise(
    State(state): State<AppState>,
    _person: SignedIn,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let req: Revise = decode_body(&body)?;
    if req.name.trim().is_empty() {
        return Err(ApiError::bad_request("name is required"));
    }
    let current = match state.deps.work.get_factory(&id).await {
        Ok(Some(factory)) => factory,
        Ok(None) => return Err(ApiError::not_found(NOT_FOUND)),
        Err(err) => return Err(ApiError::internal("failed to get factory", &err)),
    };
    let owned_entries: HashSet<String> = current.entries.iter().map(|e| e.id.clone()).collect();
    let owned_exits: HashSet<String> = current.exits.iter().map(|e| e.id.clone()).collect();
    let (lines, renamed) = lines(&state, &req.lines).await?;
    let entries = entries(&req.entries, &renamed, &owned_entries)?;
    let exits = exits(&req.exits, &renamed, &owned_exits)?;
    check_feeds(&lines, &entries, &exits).map_err(|err| ApiError::bad_request(err.to_string()))?;
    match state
        .deps
        .work
        .revise_factory(&id, &req.name, &entries, &exits, &lines, Utc::now())
        .await
    {
        Ok(Revision::Revised(factory)) => Ok(json_response(StatusCode::OK, &*factory)),
        Ok(Revision::Missing) => Err(ApiError::not_found(NOT_FOUND)),
        Ok(Revision::InUse) => Err(ApiError::conflict(
            "a removed line or exit holds units of work",
        )),
        Err(err) => Err(ApiError::internal("failed to revise factory", &err)),
    }
}

pub(super) async fn get_one(State(state): State<AppState>, Path(id): Path<String>) -> ApiResult {
    match state.deps.work.get_factory(&id).await {
        Ok(Some(factory)) => Ok(json_response(StatusCode::OK, &factory)),
        Ok(None) => Err(ApiError::not_found(NOT_FOUND)),
        Err(err) => Err(ApiError::internal("failed to get factory", &err)),
    }
}

pub(super) async fn remove(
    State(state): State<AppState>,
    _person: SignedIn,
    Path(id): Path<String>,
) -> ApiResult {
    match state.deps.work.delete_factory(&id).await {
        Ok(Removal::Removed) => Ok(json_response(
            StatusCode::OK,
            &status_body(&[("status", "deleted")]),
        )),
        Ok(Removal::Missing) => Err(ApiError::not_found(NOT_FOUND)),
        Ok(Removal::InUse) => Err(ApiError::conflict("factory holds units of work")),
        Err(err) => Err(ApiError::internal("failed to delete factory", &err)),
    }
}
