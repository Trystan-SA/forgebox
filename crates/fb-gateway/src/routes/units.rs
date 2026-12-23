use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use fb_storage::{
    Attachment, Edit, Entry, Handoff, Move, Place, RawSearch, Search, TextError, Unit, UnitFilter,
    UnitState, check_record_text, title_of,
};
use serde::{Deserialize, Serialize};

use super::projects;
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::state::{AppState, Caller, SignedIn};

const NOT_FOUND: &str = "unit of work not found";
const NOT_ON_WORKBENCH: &str = "unit of work is not on your workbench";
const NOT_REPLAYABLE: &str =
    "this run cannot be replayed: the unit is in progress or the line is gone";
const NOT_CONTINUABLE: &str = "nothing to continue: no finished line with a next one that can run";
const NOT_TAKEABLE: &str = "unit of work is not stalled, rejected or waiting";
const NOT_STALLED: &str = "unit of work is not stalled";
const NOT_IN_PROGRESS: &str = "unit of work is not in progress";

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
        .map_err(|err| ApiError::internal("failed to get unit of work", &err))?;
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
    #[serde(default)]
    q: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    since: String,
    #[serde(default)]
    newest_first: String,
    #[serde(default)]
    limit: String,
    #[serde(default)]
    offset: String,
}

fn searched(query: &ListQuery) -> Result<Search, ApiError> {
    Search::parse(RawSearch {
        text: &query.q,
        state: &query.state,
        since: &query.since,
        newest_first: &query.newest_first,
        limit: &query.limit,
        offset: &query.offset,
    })
    .map_err(|err| ApiError::bad_request(err.to_string()))
}

pub(super) async fn list(
    State(state): State<AppState>,
    caller: Caller,
    Query(query): Query<ListQuery>,
) -> ApiResult {
    let place = if query.place.is_empty() {
        None
    } else {
        Some(Place::parse(&query.place).map_err(|err| {
            ApiError::bad_request(format!("place must be workbench or factory ({err})"))
        })?)
    };
    let search = searched(&query)?;
    let filter = UnitFilter {
        holder: caller.user_id,
        project_id: Some(query.project_id).filter(|id| !id.is_empty()),
        place,
        factory_id: Some(query.factory_id).filter(|id| !id.is_empty()),
        search,
    };
    match state.deps.work.list_units(&filter).await {
        Ok(units) => Ok(json_response(StatusCode::OK, &units)),
        Err(err) => Err(ApiError::internal("failed to list units of work", &err)),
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
    SignedIn(caller): SignedIn,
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
        return Err(ApiError::internal("failed to open unit of work", &err));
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
        .map_err(|err| ApiError::internal("failed to list handoffs", &err))?;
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
    SignedIn(caller): SignedIn,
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
        .map_err(|err| ApiError::internal("failed to update unit of work", &err))?;
    settle(outcome, &caller, NOT_ON_WORKBENCH)
}

pub(super) async fn take(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(id): Path<String>,
) -> ApiResult {
    let outcome = state
        .deps
        .work
        .take_unit(&id, &caller.user_id)
        .await
        .map_err(|err| ApiError::internal("failed to take unit of work", &err))?;
    settle(outcome, &caller, NOT_TAKEABLE)
}

pub(super) async fn relaunch(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(id): Path<String>,
) -> ApiResult {
    let outcome = state
        .deps
        .work
        .relaunch_unit(&id, &caller.user_id)
        .await
        .map_err(|err| ApiError::internal("failed to relaunch unit of work", &err))?;
    settle(outcome, &caller, NOT_STALLED)
}

pub(super) async fn replay(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path((id, run_id)): Path<(String, String)>,
) -> ApiResult {
    visible_unit(&state, &caller, &id).await?;
    let outcome = state
        .deps
        .work
        .replay_unit(&id, &caller.user_id, &run_id)
        .await
        .map_err(|err| ApiError::internal("failed to replay the run", &err))?;
    settle(outcome, &caller, NOT_REPLAYABLE)
}

pub(super) async fn resume_chain(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(id): Path<String>,
) -> ApiResult {
    visible_unit(&state, &caller, &id).await?;
    let outcome = state
        .deps
        .work
        .continue_unit(&id, &caller.user_id)
        .await
        .map_err(|err| ApiError::internal("failed to continue the unit of work", &err))?;
    settle(outcome, &caller, NOT_CONTINUABLE)
}

pub(super) async fn cancel(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(id): Path<String>,
) -> ApiResult {
    let outcome = state
        .deps
        .work
        .cancel_unit(&id, &caller.user_id)
        .await
        .map_err(|err| ApiError::internal("failed to cancel the run", &err))?;
    settle(outcome, &caller, NOT_IN_PROGRESS)
}

pub(super) async fn pause(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(id): Path<String>,
) -> ApiResult {
    set_paused(&state, &caller, &id, true).await
}

pub(super) async fn resume(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path(id): Path<String>,
) -> ApiResult {
    set_paused(&state, &caller, &id, false).await
}

async fn set_paused(state: &AppState, caller: &Caller, id: &str, paused: bool) -> ApiResult {
    let unit = visible_unit(state, caller, id).await?;
    let found = state
        .deps
        .work
        .set_paused(id, paused)
        .await
        .map_err(|err| ApiError::internal("failed to pause or resume the run", &err))?;
    if !found {
        return Err(ApiError::conflict("no run is going"));
    }
    Ok(json_response(StatusCode::OK, &unit))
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
    SignedIn(caller): SignedIn,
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
        .map_err(|err| ApiError::internal("failed to get factory", &err))?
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
        .map_err(|err| ApiError::internal("failed to send unit of work", &err))?;
    settle(outcome, &caller, NOT_ON_WORKBENCH)
}

#[derive(Debug, Default, Deserialize)]
struct Reject {
    #[serde(default, deserialize_with = "nullable")]
    reason: String,
}

pub(super) async fn reject(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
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
        .reject_unit(&id, &caller.user_id, &req.reason)
        .await
        .map_err(|err| ApiError::internal("failed to reject unit of work", &err))?;
    settle(outcome, &caller, NOT_IN_PROGRESS)
}

pub(super) async fn journal(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> ApiResult {
    visible_unit(&state, &caller, &id).await?;
    match state.deps.work.list_journal(&id).await {
        Ok(records) => Ok(json_response(StatusCode::OK, &records)),
        Err(err) => Err(ApiError::internal("failed to list journal", &err)),
    }
}

pub(super) async fn runs(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> ApiResult {
    visible_unit(&state, &caller, &id).await?;
    match state.deps.work.list_runs(&id).await {
        Ok(runs) => Ok(json_response(StatusCode::OK, &runs)),
        Err(err) => Err(ApiError::internal("failed to list runs", &err)),
    }
}

#[derive(Debug, Default, Deserialize)]
struct Receive {
    #[serde(default, deserialize_with = "nullable")]
    text: String,
    #[serde(default)]
    fields: Option<serde_json::Map<String, serde_json::Value>>,
}

struct Received {
    request: String,
    title: String,
    journal: String,
    attachments: Vec<Attachment>,
}

fn received(entry: &Entry, req: Receive) -> Result<Received, ApiError> {
    match (&entry.form, req.fields) {
        (Some(form), Some(fields)) => {
            let sent = form
                .submit(&fields)
                .map_err(|err| ApiError::bad_request(err.to_string()))?;
            let journal = serde_json::to_string_pretty(&sent.payload)
                .map_err(|err| ApiError::internal("failed to encode request", &err))?;
            Ok(Received {
                request: sent.text,
                title: sent.title,
                journal,
                attachments: sent.attachments,
            })
        }
        (Some(_), None) => Err(ApiError::bad_request("fields are required")),
        (None, Some(_)) => Err(ApiError::bad_request("this entry has no form")),
        (None, None) => {
            check_record_text(&req.text).map_err(|err| match err {
                TextError::Missing => ApiError::bad_request("text is required"),
                TextError::TooLong => ApiError::bad_request(err.to_string()),
            })?;
            Ok(Received {
                title: title_of(&req.text),
                journal: req.text.clone(),
                request: req.text,
                attachments: Vec::new(),
            })
        }
    }
}

pub(super) async fn receive(
    State(state): State<AppState>,
    SignedIn(caller): SignedIn,
    Path((factory_id, entry_id)): Path<(String, String)>,
    body: Bytes,
) -> ApiResult {
    let req: Receive = decode_body(&body)?;
    let factory = state
        .deps
        .work
        .get_factory(&factory_id)
        .await
        .map_err(|err| ApiError::internal("failed to get factory", &err))?
        .ok_or_else(|| ApiError::not_found("factory not found"))?;
    let entry = factory
        .entries
        .iter()
        .find(|entry| entry.id == entry_id)
        .ok_or_else(|| ApiError::not_found("entry not found"))?;
    if entry.detached {
        return Err(ApiError::conflict("entry is not connected to a line"));
    }
    let got = received(entry, req)?;
    let line_id = factory
        .line_fed_by(entry)
        .ok_or_else(|| ApiError::conflict("factory has no line"))?;
    let now = Utc::now();
    let unit = Unit {
        id: uuid::Uuid::new_v4().to_string(),
        project_id: factory.project_id.clone(),
        title: got.title,
        request: got.request,
        branch: String::new(),
        place: Place::Factory,
        holder: String::new(),
        factory_id: factory.id.clone(),
        line_id,
        node_id: String::new(),
        state: Some(UnitState::InProgress),
        reason: String::new(),
        created_by: caller.user_id,
        created_at: now,
        updated_at: now,
    };
    let actor = format!("{} ({})", entry.name, entry.kind.as_str());
    state
        .deps
        .work
        .receive_request(&unit, &actor, &got.journal, &got.attachments)
        .await
        .map_err(|err| ApiError::internal("failed to receive request", &err))?;
    Ok(json_response(StatusCode::CREATED, &unit))
}

pub(super) async fn attachments(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> ApiResult {
    visible_unit(&state, &caller, &id).await?;
    match state.deps.work.list_attachments(&id).await {
        Ok(list) => Ok(json_response(StatusCode::OK, &list)),
        Err(err) => Err(ApiError::internal("failed to list attachments", &err)),
    }
}

pub(super) async fn attachment(
    State(state): State<AppState>,
    caller: Caller,
    Path((id, attachment_id)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    visible_unit(&state, &caller, &id).await?;
    let found = state
        .deps
        .work
        .get_attachment(&id, &attachment_id)
        .await
        .map_err(|err| ApiError::internal("failed to get attachment", &err))?
        .ok_or_else(|| ApiError::not_found("attachment not found"))?;
    let media_type = HeaderValue::from_str(&found.media_type)
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, media_type),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, max-age=3600"),
            ),
        ],
        found.bytes,
    )
        .into_response())
}
