use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use fb_storage::{
    Attachment, Edit, Entry, Handoff, Move, Place, Search, TextError, Unit, UnitFilter, UnitState,
    check_record_text, title_of,
};
use serde::{Deserialize, Serialize};

use super::projects;
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::state::{AppState, Caller};

const NOT_FOUND: &str = "unit of work not found";
const NOT_ON_WORKBENCH: &str = "unit of work is not on your workbench";
const NOT_TAKEABLE: &str = "unit of work is not stalled, rejected or waiting";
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

const MAX_LIMIT: i64 = 100;

fn searched(query: &ListQuery) -> Result<Search, ApiError> {
    let state = if query.state.is_empty() {
        None
    } else {
        Some(UnitState::parse(&query.state).map_err(|_| {
            ApiError::bad_request("state must be in_progress, waiting, stalled, rejected or done")
        })?)
    };
    let since = if query.since.is_empty() {
        None
    } else {
        Some(
            DateTime::parse_from_rfc3339(&query.since)
                .map_err(|_| ApiError::bad_request("since must be an RFC 3339 time"))?
                .with_timezone(&Utc),
        )
    };
    let newest_first = match query.newest_first.as_str() {
        "" | "false" => false,
        "true" => true,
        _ => return Err(ApiError::bad_request("newest_first must be true or false")),
    };
    let limit = if query.limit.is_empty() {
        None
    } else {
        let n = query
            .limit
            .parse::<i64>()
            .ok()
            .filter(|n| (1..=MAX_LIMIT).contains(n))
            .ok_or_else(|| ApiError::bad_request("limit must be between 1 and 100"))?;
        Some(n)
    };
    let offset = if query.offset.is_empty() {
        0
    } else {
        query
            .offset
            .parse::<i64>()
            .ok()
            .filter(|n| *n >= 0)
            .ok_or_else(|| ApiError::bad_request("offset must be 0 or more"))?
    };
    Ok(Search {
        text: query.q.clone(),
        state,
        since,
        newest_first,
        limit,
        offset,
    })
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
        .map_err(|err| ApiError::internal("failed to update unit of work", &err))?;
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
        .map_err(|err| ApiError::internal("failed to take unit of work", &err))?;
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
    caller: Caller,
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
