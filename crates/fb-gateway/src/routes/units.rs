use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::Utc;
use fb_storage::{Edit, Handoff, Move, Place, Unit, UnitFilter};
use serde::{Deserialize, Serialize};

use super::projects;
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::state::{AppState, Caller};

const NOT_FOUND: &str = "unit of work not found";
const NOT_ON_WORKBENCH: &str = "unit of work is not on your workbench";
const NOT_TAKEABLE: &str = "unit of work is not stalled, rejected or waiting";
const NOT_IN_PROGRESS: &str = "unit of work is not in progress";

fn failed(err: &fb_storage::Error, message: &'static str) -> ApiError {
    tracing::error!(error = %err, "{message}");
    ApiError::internal(message)
}

fn settle(outcome: Move, caller: &Caller, refusal: &'static str) -> ApiResult {
    match outcome {
        Move::Moved(unit) => Ok(json_response(StatusCode::OK, &unit)),
        Move::Refused(unit) if unit.visible_to(&caller.user_id) => Err(ApiError::conflict(refusal)),
        Move::Refused(_) | Move::Missing => Err(ApiError::not_found(NOT_FOUND)),
    }
}

pub(super) async fn visible_unit(
    state: &AppState,
    caller: &Caller,
    id: &str,
) -> Result<Unit, ApiError> {
    let unit = state
        .deps
        .work
        .get_unit(id)
        .await
        .map_err(|err| failed(&err, "failed to get unit of work"))?;
    unit.filter(|unit| unit.visible_to(&caller.user_id))
        .ok_or_else(|| ApiError::not_found(NOT_FOUND))
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct ListQuery {
    #[serde(default)]
    project_id: String,
    #[serde(default)]
    place: String,
    #[serde(default)]
    factory_id: String,
}

pub(super) async fn list(
    State(state): State<AppState>,
    caller: Caller,
    Query(query): Query<ListQuery>,
) -> ApiResult {
    let place = if query.place.is_empty() {
        None
    } else {
        Some(
            Place::parse(&query.place)
                .map_err(|_| ApiError::bad_request("place must be workbench or factory"))?,
        )
    };
    let filter = UnitFilter {
        holder: caller.user_id,
        project_id: Some(query.project_id).filter(|id| !id.is_empty()),
        place,
        factory_id: Some(query.factory_id).filter(|id| !id.is_empty()),
    };
    match state.deps.work.list_units(&filter).await {
        Ok(units) => Ok(json_response(StatusCode::OK, &units)),
        Err(err) => Err(failed(&err, "failed to list units of work")),
    }
}

#[derive(Debug, Default, Deserialize)]
struct Open {
    #[serde(default, deserialize_with = "nullable")]
    project_id: String,
    #[serde(default, deserialize_with = "nullable")]
    title: String,
    #[serde(default, deserialize_with = "nullable")]
    request: String,
    #[serde(default, deserialize_with = "nullable")]
    branch: String,
}

pub(super) async fn create(
    State(state): State<AppState>,
    caller: Caller,
    body: Bytes,
) -> ApiResult {
    let req: Open = decode_body(&body)?;
    if req.title.trim().is_empty() {
        return Err(ApiError::bad_request("title is required"));
    }
    let project = projects::known(&state, &req.project_id).await?;
    let now = Utc::now();
    let unit = Unit {
        id: uuid::Uuid::new_v4().to_string(),
        project_id: project.id,
        title: req.title,
        request: req.request,
        branch: req.branch,
        place: Place::Workbench,
        holder: caller.user_id.clone(),
        factory_id: String::new(),
        line_id: String::new(),
        node_id: String::new(),
        state: None,
        reason: String::new(),
        created_by: caller.user_id,
        created_at: now,
        updated_at: now,
    };
    if let Err(err) = state.deps.work.create_unit(&unit).await {
        return Err(failed(&err, "failed to open unit of work"));
    }
    Ok(json_response(StatusCode::CREATED, &unit))
}

#[derive(Serialize)]
struct WithHistory {
    #[serde(flatten)]
    unit: Unit,
    history: Vec<Handoff>,
}

pub(super) async fn get_one(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> ApiResult {
    let unit = visible_unit(&state, &caller, &id).await?;
    let history = state
        .deps
        .work
        .list_handoffs(&id)
        .await
        .map_err(|err| failed(&err, "failed to list handoffs"))?;
    Ok(json_response(
        StatusCode::OK,
        &WithHistory { unit, history },
    ))
}

#[derive(Debug, Default, Deserialize)]
struct Update {
    title: Option<String>,
    request: Option<String>,
    branch: Option<String>,
}

pub(super) async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let req: Update = decode_body(&body)?;
    if req
        .title
        .as_ref()
        .is_some_and(|title| title.trim().is_empty())
    {
        return Err(ApiError::bad_request("title is required"));
    }
    let edit = Edit {
        title: req.title,
        request: req.request,
        branch: req.branch,
    };
    let outcome = state
        .deps
        .work
        .edit_unit(&id, &caller.user_id, &edit)
        .await
        .map_err(|err| failed(&err, "failed to update unit of work"))?;
    settle(outcome, &caller, NOT_ON_WORKBENCH)
}

pub(super) async fn take(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> ApiResult {
    let outcome = state
        .deps
        .work
        .take_unit(&id, &caller.user_id)
        .await
        .map_err(|err| failed(&err, "failed to take unit of work"))?;
    settle(outcome, &caller, NOT_TAKEABLE)
}

#[derive(Debug, Default, Deserialize)]
struct Send {
    #[serde(default, deserialize_with = "nullable")]
    factory_id: String,
    #[serde(default, deserialize_with = "nullable")]
    line_id: String,
}

pub(super) async fn send(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let req: Send = decode_body(&body)?;
    let unit = visible_unit(&state, &caller, &id).await?;
    if !unit.on_workbench_of(&caller.user_id) {
        return Err(ApiError::conflict(NOT_ON_WORKBENCH));
    }
    let factory = state
        .deps
        .work
        .get_factory(&req.factory_id)
        .await
        .map_err(|err| failed(&err, "failed to get factory"))?
        .ok_or_else(|| ApiError::not_found("factory not found"))?;
    if factory.project_id != unit.project_id {
        return Err(ApiError::bad_request("factory belongs to another project"));
    }
    if !factory.has_line(&req.line_id) {
        return Err(ApiError::bad_request(
            "line_id is not a line of this factory",
        ));
    }
    let outcome = state
        .deps
        .work
        .send_unit(&id, &caller.user_id, &req.factory_id, &req.line_id)
        .await
        .map_err(|err| failed(&err, "failed to send unit of work"))?;
    settle(outcome, &caller, NOT_ON_WORKBENCH)
}

#[derive(Debug, Default, Deserialize)]
struct Reject {
    #[serde(default, deserialize_with = "nullable")]
    reason: String,
}

pub(super) async fn reject(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let req: Reject = decode_body(&body)?;
    if req.reason.trim().is_empty() {
        return Err(ApiError::bad_request("reason is required"));
    }
    let outcome = state
        .deps
        .work
        .reject_unit(&id, &req.reason)
        .await
        .map_err(|err| failed(&err, "failed to reject unit of work"))?;
    settle(outcome, &caller, NOT_IN_PROGRESS)
}
