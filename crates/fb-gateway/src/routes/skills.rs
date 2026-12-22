use std::collections::HashSet;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use fb_storage::{Attach, Factory, Fields, Removal, Rewrite, Saved, Scope, Shift, Skill, SkillUse};
use serde::{Deserialize, Serialize};

use super::{projects, status_body, units};
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::state::{AppState, Caller, SignedIn};

const NOT_FOUND: &str = "skill not found";
const NAME_USED: &str = "skill name already used";
const ALREADY_SHARED: &str = "skill is already shared";
const NOT_SHARED: &str = "skill is not shared";
const CHANGED: &str = "a skill changed while the line was updated, try again";

#[derive(Serialize)]
struct Summary<'a> {
    id: &'a str,
    project_id: &'a str,
    name: &'a str,
    description: &'a str,
    scope: Scope,
    owner: &'a str,
    created_by: &'a str,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl<'a> From<&'a Skill> for Summary<'a> {
    fn from(skill: &'a Skill) -> Self {
        Self {
            id: &skill.id,
            project_id: &skill.project_id,
            name: &skill.name,
            description: &skill.description,
            scope: skill.scope,
            owner: &skill.owner,
            created_by: &skill.created_by,
            created_at: skill.created_at,
            updated_at: skill.updated_at,
        }
    }
}

async fn visible_skill(state: &AppState, caller: &Caller, id: &str) -> Result<Skill, ApiError> {
    state
        .deps
        .work
        .get_skill(id)
        .await
        .map_err(|err| ApiError::internal("failed to get skill", &err))?
        .filter(|skill| skill.visible_to(&caller.user_id))
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct ListQuery {
    #[serde(default)]
    project_id: String,
    #[serde(default)]
    scope: String,
}

pub(super) async fn list(
    State(state): State<AppState>,
    caller: Caller,
    Query(query): Query<ListQuery>,
) -> ApiResult {
    let scope = if query.scope.is_empty() {
        None
    } else {
        Some(
            Scope::parse(&query.scope)
                .map_err(|_| ApiError::bad_request("scope must be personal or project"))?,
        )
    };
    let project = projects::known(&state, &query.project_id).await?;
    let skills = state
        .deps
        .work
        .list_skills(&project.id, &caller.user_id)
        .await
        .map_err(|err| ApiError::internal("failed to list skills", &err))?;
    let summaries: Vec<Summary> = skills
        .iter()
        .filter(|skill| scope.is_none_or(|scope| skill.scope == scope))
        .map(Summary::from)
        .collect();
    Ok(json_response(StatusCode::OK, &summaries))
}

#[derive(Debug, Default, Deserialize)]
struct Create {
    #[serde(default, deserialize_with = "nullable")]
    project_id: String,
    #[serde(default, deserialize_with = "nullable")]
    name: String,
    #[serde(default, deserialize_with = "nullable")]
    description: String,
    #[serde(default, deserialize_with = "nullable")]
    instructions: String,
    #[serde(default, deserialize_with = "nullable")]
    scope: String,
}

pub(super) async fn create(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    body: Bytes,
) -> ApiResult {
    let req: Create = decode_body(&body)?;
    let fields = Fields::parse(&req.name, &req.description, &req.instructions)
        .map_err(|err| ApiError::bad_request(err.to_string()))?;
    let scope = if req.scope.is_empty() {
        Scope::Personal
    } else {
        Scope::parse(&req.scope)
            .map_err(|_| ApiError::bad_request("scope must be personal or project"))?
    };
    let project = projects::known(&state, &req.project_id).await?;
    let skill = Skill::draft(
        uuid::Uuid::new_v4().to_string(),
        project.id,
        fields,
        scope,
        &caller.user_id,
        Utc::now(),
    );
    match state.deps.work.create_skill(&skill).await {
        Ok(Saved::Saved(saved)) => Ok(json_response(StatusCode::CREATED, &saved)),
        Ok(Saved::NameTaken) => Err(ApiError::conflict(NAME_USED)),
        Ok(Saved::Missing) => Err(ApiError::not_found(NOT_FOUND)),
        Err(err) => Err(ApiError::internal("failed to create skill", &err)),
    }
}

#[derive(Serialize)]
struct WithLines {
    #[serde(flatten)]
    skill: Skill,
    lines: Vec<SkillUse>,
}

pub(super) async fn get_one(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> ApiResult {
    let skill = visible_skill(&state, &caller, &id).await?;
    let lines = state
        .deps
        .work
        .skill_uses(&id)
        .await
        .map_err(|err| ApiError::internal("failed to list where a skill is used", &err))?;
    Ok(json_response(StatusCode::OK, &WithLines { skill, lines }))
}

#[derive(Debug, Default, Deserialize)]
struct Update {
    name: Option<String>,
    description: Option<String>,
    instructions: Option<String>,
}

pub(super) async fn update(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let req: Update = decode_body(&body)?;
    let rewrite = Rewrite::parse(
        req.name.as_deref(),
        req.description.as_deref(),
        req.instructions.as_deref(),
    )
    .map_err(|err| ApiError::bad_request(err.to_string()))?;
    visible_skill(&state, &caller, &id).await?;
    match state
        .deps
        .work
        .rewrite_skill(&id, &caller.user_id, &rewrite)
        .await
    {
        Ok(Saved::Saved(saved)) => Ok(json_response(StatusCode::OK, &saved)),
        Ok(Saved::NameTaken) => Err(ApiError::conflict(NAME_USED)),
        Ok(Saved::Missing) => Err(ApiError::not_found(NOT_FOUND)),
        Err(err) => Err(ApiError::internal("failed to update skill", &err)),
    }
}

pub(super) async fn remove(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(id): Path<String>,
) -> ApiResult {
    match state.deps.work.delete_skill(&id, &caller.user_id).await {
        Ok(Removal::Removed) => Ok(json_response(
            StatusCode::OK,
            &status_body(&[("status", "deleted")]),
        )),
        Ok(Removal::Missing | Removal::InUse) => Err(ApiError::not_found(NOT_FOUND)),
        Err(err) => Err(ApiError::internal("failed to delete skill", &err)),
    }
}

fn shifted(outcome: Shift, refusal: &'static str) -> ApiResult {
    match outcome {
        Shift::Shifted(skill) => Ok(json_response(StatusCode::OK, &skill)),
        Shift::NameTaken => Err(ApiError::conflict(NAME_USED)),
        Shift::Refused(_) => Err(ApiError::conflict(refusal)),
        Shift::Missing => Err(ApiError::not_found(NOT_FOUND)),
    }
}

pub(super) async fn share(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(id): Path<String>,
) -> ApiResult {
    let outcome = state
        .deps
        .work
        .share_skill(&id, &caller.user_id)
        .await
        .map_err(|err| ApiError::internal("failed to share skill", &err))?;
    shifted(outcome, ALREADY_SHARED)
}

pub(super) async fn unshare(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(id): Path<String>,
) -> ApiResult {
    let outcome = state
        .deps
        .work
        .unshare_skill(&id, &caller.user_id)
        .await
        .map_err(|err| ApiError::internal("failed to unshare skill", &err))?;
    shifted(outcome, NOT_SHARED)
}

#[derive(Serialize)]
struct Loadable<'a> {
    id: &'a str,
    name: &'a str,
    description: &'a str,
    scope: Scope,
    enabled: bool,
}

async fn loadable_of(
    state: &AppState,
    caller: &Caller,
    unit_id: &str,
    project_id: &str,
) -> Result<(Vec<Skill>, Vec<String>), ApiError> {
    let skills = state
        .deps
        .work
        .list_skills(project_id, &caller.user_id)
        .await
        .map_err(|err| ApiError::internal("failed to list skills", &err))?;
    let disabled = state
        .deps
        .work
        .disabled_skills(unit_id)
        .await
        .map_err(|err| ApiError::internal("failed to list disabled skills", &err))?;
    Ok((skills, disabled))
}

fn loadable_reply(skills: &[Skill], disabled: &[String]) -> axum::response::Response {
    let off: HashSet<&str> = disabled.iter().map(String::as_str).collect();
    let rows: Vec<Loadable> = skills
        .iter()
        .map(|skill| Loadable {
            id: &skill.id,
            name: &skill.name,
            description: &skill.description,
            scope: skill.scope,
            enabled: !off.contains(skill.id.as_str()),
        })
        .collect();
    json_response(StatusCode::OK, &rows)
}

async fn held_unit(
    state: &AppState,
    caller: &Caller,
    id: &str,
) -> Result<fb_storage::Unit, ApiError> {
    let unit = units::visible_unit(state, caller, id).await?;
    if unit.on_workbench_of(&caller.user_id) {
        Ok(unit)
    } else {
        Err(ApiError::not_found("unit of work not found"))
    }
}

pub(super) async fn unit_skills(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> ApiResult {
    let unit = held_unit(&state, &caller, &id).await?;
    let (skills, disabled) = loadable_of(&state, &caller, &id, &unit.project_id).await?;
    Ok(loadable_reply(&skills, &disabled))
}

#[derive(Debug, Default, Deserialize)]
struct Disable {
    #[serde(default, deserialize_with = "nullable")]
    disabled: Vec<String>,
}

pub(super) async fn set_unit_skills(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let req: Disable = decode_body(&body)?;
    let unit = held_unit(&state, &caller, &id).await?;
    let (skills, _) = loadable_of(&state, &caller, &id, &unit.project_id).await?;
    let known: HashSet<&str> = skills.iter().map(|skill| skill.id.as_str()).collect();
    for skill_id in &req.disabled {
        if !known.contains(skill_id.as_str()) {
            return Err(ApiError::bad_request(format!("unknown skill: {skill_id}")));
        }
    }
    state
        .deps
        .work
        .set_disabled_skills(&id, &req.disabled)
        .await
        .map_err(|err| ApiError::internal("failed to set disabled skills", &err))?;
    let (skills, disabled) = loadable_of(&state, &caller, &id, &unit.project_id).await?;
    Ok(loadable_reply(&skills, &disabled))
}

#[derive(Debug, Default, Deserialize)]
struct SetLine {
    #[serde(default, deserialize_with = "nullable")]
    skills: Vec<String>,
}

pub(super) async fn set_line_skills(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path((factory_id, automation_id)): Path<(String, String)>,
    body: Bytes,
) -> ApiResult {
    let req: SetLine = decode_body(&body)?;
    let factory: Factory = state
        .deps
        .work
        .get_factory(&factory_id)
        .await
        .map_err(|err| ApiError::internal("failed to get factory", &err))?
        .ok_or_else(|| ApiError::not_found("factory not found"))?;
    if !factory.has_line(&automation_id) {
        return Err(ApiError::not_found("line not found"));
    }
    let mut seen = HashSet::new();
    for skill_id in &req.skills {
        if !seen.insert(skill_id.as_str()) {
            return Err(ApiError::bad_request(format!(
                "skill listed twice: {skill_id}"
            )));
        }
        let skill = state
            .deps
            .work
            .get_skill(skill_id)
            .await
            .map_err(|err| ApiError::internal("failed to get skill", &err))?
            .filter(|skill| {
                skill.project_id == factory.project_id && skill.visible_to(&caller.user_id)
            })
            .ok_or_else(|| ApiError::bad_request(format!("unknown skill: {skill_id}")))?;
        if skill.scope == Scope::Personal {
            return Err(ApiError::bad_request(format!(
                "skill is personal: {}",
                skill.name
            )));
        }
    }
    match state
        .deps
        .work
        .set_line_skills(&factory_id, &automation_id, &req.skills)
        .await
    {
        Ok(Attach::Set) => {}
        Ok(Attach::Missing) => return Err(ApiError::not_found("line not found")),
        Ok(Attach::Refused(_)) => return Err(ApiError::conflict(CHANGED)),
        Err(err) => return Err(ApiError::internal("failed to set line skills", &err)),
    }
    match state.deps.work.get_factory(&factory_id).await {
        Ok(Some(factory)) => Ok(json_response(StatusCode::OK, &factory)),
        Ok(None) => Err(ApiError::not_found("factory not found")),
        Err(err) => Err(ApiError::internal("failed to get factory", &err)),
    }
}
