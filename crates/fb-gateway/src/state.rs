//! Shared state of the handlers and the caller identity.

use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use fb_crypto::SecretBox;
use fb_engine::Approvals;
use fb_plugins::Registry;
use fb_storage::GitHubAppStore;

use crate::dashboard::Dashboard;
use crate::http::ApiError;
use crate::hub::Hub;
use crate::ports::{BrainApi, GitHub, Store, TaskDispatcher, TaskTokenResolver, Work};
use crate::setup_guard::SetupGuard;

/// Caller id when no bearer token is sent.
pub const ANONYMOUS: &str = "anonymous";
/// Caller id of every bearer token that is not a task token (the Go stub,
/// see specs 4.2.2: tokens are not validated).
pub const AUTHENTICATED_USER: &str = "authenticated-user";
/// Prefix of the WebSocket fan-out key derived from a bearer token.
pub const AUDIENCE_PREFIX: &str = "tok:";

/// What the handlers need, built once at startup. Every field is immutable
/// configuration or a handle to shared infrastructure (specs 14.2.4).
pub struct Deps {
    /// All the REST stores.
    pub store: Arc<dyn Store>,
    pub work: Arc<dyn Work>,
    pub github_apps: Arc<dyn GitHubAppStore>,
    pub github: Arc<dyn GitHub>,
    /// Providers and tools.
    pub registry: Arc<Registry>,
    /// Brain feature; `None` answers 503 on the brain routes.
    pub brain: Option<Arc<dyn BrainApi>>,
    /// Key for provider secrets; `None` answers 503 on provider creation.
    pub secret_box: Option<Arc<SecretBox>>,
    /// Resolves `fbtask_…` tokens; `None` makes them invalid.
    pub task_tokens: Option<Arc<dyn TaskTokenResolver>>,
    /// Human decisions on destructive tool calls; `None` drops inbound
    /// `tool_approval` messages.
    pub approvals: Option<Approvals>,
    /// Runs new tasks in this process; `None` leaves them to the workers.
    pub dispatcher: Option<Arc<dyn TaskDispatcher>>,
    /// Value of `FORGEBOX_FIRST_PASSWORD`; `None` disables `POST /api/v1/setup`.
    pub first_password: Option<String>,
    /// Static files of the dashboard, served under `/`.
    pub dashboard: Option<Dashboard>,
}

/// Cloneable handle to the dependencies and the hub.
#[derive(Clone)]
pub struct AppState {
    pub(crate) deps: Arc<Deps>,
    pub(crate) hub: Hub,
    pub(crate) setup_guard: Arc<SetupGuard>,
}

impl AppState {
    pub(crate) fn new(deps: Deps, hub: Hub) -> Self {
        Self {
            deps: Arc::new(deps),
            hub,
            setup_guard: Arc::default(),
        }
    }
}

/// The identity of the caller, resolved from the `Authorization` header like
/// the Go `userID`: no bearer token is `anonymous`, a task token is the user
/// it was issued for, any other token is `authenticated-user`.
///
/// Extraction fails with 401 `invalid token` for a token with the task-token
/// prefix that does not resolve. Go let such a request through with an empty
/// user id, which the list handlers read as "no filter", exposing every
/// user's records to anyone sending `Bearer fbtask_x`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// Owner id stored on the records the caller creates and used to filter
    /// the lists.
    pub user_id: String,
    /// WebSocket fan-out key for events about the caller's tasks; empty when
    /// nobody could be listening.
    pub audience: String,
}

impl Caller {
    pub(crate) async fn resolve(
        authorization: Option<&str>,
        tokens: Option<&Arc<dyn TaskTokenResolver>>,
    ) -> Result<Self, ApiError> {
        let Some(token) = authorization.and_then(|v| v.strip_prefix("Bearer ")) else {
            return Ok(Self {
                user_id: ANONYMOUS.to_owned(),
                audience: String::new(),
            });
        };
        if token.starts_with(fb_tasktoken::PREFIX) {
            let Some(tokens) = tokens else {
                return Err(ApiError::invalid_token());
            };
            return match tokens.resolve(token).await {
                Ok(Some(user_id)) => Ok(Self {
                    audience: user_id.clone(),
                    user_id,
                }),
                Ok(None) => Err(ApiError::invalid_token()),
                Err(err) => {
                    tracing::error!(error = %err, "resolve task token");
                    Err(ApiError::invalid_token())
                }
            };
        }
        Ok(Self {
            user_id: AUTHENTICATED_USER.to_owned(),
            audience: audience_for_token(token),
        })
    }
}

/// The hub key a WebSocket authenticated with `token` registers under.
pub fn audience_for_token(token: &str) -> String {
    let token = token.trim();
    if token.is_empty() {
        String::new()
    } else {
        format!("{AUDIENCE_PREFIX}{token}")
    }
}

impl FromRequestParts<AppState> for Caller {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let header = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok());
        Self::resolve(header, state.deps.task_tokens.as_ref())
            .await
            .map_err(IntoResponse::into_response)
    }
}
