use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use fb_crypto::SecretBox;
use fb_engine::Approvals;
use fb_plugins::Registry;
use fb_storage::{GitHubAppStore, GitHubConnectionStore};

use crate::dashboard::Dashboard;
use crate::http::ApiError;
use crate::hub::Hub;
use crate::ports::{
    Accounts, GitHub, Store, TaskDispatcher, TaskTokenResolver, Work, WorkbenchApi,
};
use crate::setup_guard::SetupGuard;

pub const ANONYMOUS: &str = "anonymous";
pub const AUTHENTICATED_USER: &str = "authenticated-user";
pub const AUDIENCE_PREFIX: &str = "tok:";

pub struct SharedApp {
    pub client_id: String,
    pub slug: String,
}

impl SharedApp {
    #[must_use]
    pub fn from_parts(client_id: &str, slug: &str) -> Option<Self> {
        let (client_id, slug) = (client_id.trim(), slug.trim());
        let word = |value: &str, extra: &[char]| {
            !value.is_empty()
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || extra.contains(&c))
        };
        (word(client_id, &['-', '_', '.']) && word(slug, &['-'])).then(|| Self {
            client_id: client_id.to_owned(),
            slug: slug.to_owned(),
        })
    }

    #[must_use]
    pub fn install_url(&self) -> String {
        format!("https://github.com/apps/{}/installations/new", self.slug)
    }
}

pub struct Deps {
    pub store: Arc<dyn Store>,
    pub work: Arc<dyn Work>,
    pub workbench: Option<Arc<dyn WorkbenchApi>>,
    pub accounts: Arc<dyn Accounts>,
    pub github_apps: Arc<dyn GitHubAppStore>,
    pub github_connections: Arc<dyn GitHubConnectionStore>,
    pub github: Arc<dyn GitHub>,
    pub shared_app: Option<SharedApp>,
    pub registry: Arc<Registry>,
    pub secret_box: Option<Arc<SecretBox>>,
    pub task_tokens: Option<Arc<dyn TaskTokenResolver>>,
    pub approvals: Option<Approvals>,
    pub dispatcher: Option<Arc<dyn TaskDispatcher>>,
    pub first_password: Option<String>,
    pub dashboard: Option<Dashboard>,
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    pub user_id: String,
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
                Err(err) => Err(ApiError::internal("failed to check the task token", &*err)),
            };
        }
        Ok(Self {
            user_id: AUTHENTICATED_USER.to_owned(),
            audience: audience_for_token(token),
        })
    }
}

pub const SIGN_IN_AGAIN: &str = "sign in again";
pub const MANAGERS_ONLY: &str = "only an administrator or a manager can do this";
pub const PEOPLE_ONLY: &str = "only a signed-in person can do this";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manager(pub Caller);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedIn(pub Caller);

async fn account_of(
    parts: &Parts,
    state: &AppState,
    task_token_refusal: &'static str,
) -> Result<(Caller, fb_auth::Role), ApiError> {
    let header = authorization(&parts.headers)?;
    let token = header
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, SIGN_IN_AGAIN))?;
    if token.starts_with(fb_tasktoken::PREFIX) {
        return Err(ApiError::new(StatusCode::FORBIDDEN, task_token_refusal));
    }
    let caller = Caller::resolve(header, state.deps.task_tokens.as_ref()).await?;
    let role = state
        .deps
        .accounts
        .role(token)
        .await
        .map_err(|err| ApiError::internal("failed to check the caller", &*err))?
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, SIGN_IN_AGAIN))?;
    Ok((caller, role))
}

impl FromRequestParts<AppState> for Manager {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        match account_of(parts, state, MANAGERS_ONLY).await {
            Ok((caller, role)) if role.may_manage() => Ok(Self(caller)),
            Ok(_) => Err(ApiError::new(StatusCode::FORBIDDEN, MANAGERS_ONLY).into_response()),
            Err(err) => Err(err.into_response()),
        }
    }
}

impl FromRequestParts<AppState> for SignedIn {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        account_of(parts, state, PEOPLE_ONLY)
            .await
            .map(|(caller, _)| Self(caller))
            .map_err(IntoResponse::into_response)
    }
}

pub(crate) fn authorization(headers: &HeaderMap) -> Result<Option<&str>, ApiError> {
    headers
        .get(AUTHORIZATION)
        .map(|value| {
            value.to_str().map_err(|err| {
                ApiError::bad_request(format!(
                    "the Authorization header must be visible ASCII ({err})"
                ))
            })
        })
        .transpose()
}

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
        let header = authorization(&parts.headers).map_err(IntoResponse::into_response)?;
        Self::resolve(header, state.deps.task_tokens.as_ref())
            .await
            .map_err(IntoResponse::into_response)
    }
}

#[cfg(test)]
mod shared_app_tests {
    use rstest::rstest;

    use super::SharedApp;

    #[rstest]
    #[case::both("Iv23liShared", "forgebox", true)]
    #[case::padded("  Iv23liShared ", " forgebox ", true)]
    #[case::no_client_id("", "forgebox", false)]
    #[case::no_slug("Iv23liShared", "", false)]
    #[case::neither("", "", false)]
    #[case::blank("  ", "  ", false)]
    #[case::slug_with_a_path("Iv23liShared", "forgebox/../x", false)]
    #[case::slug_with_a_query("Iv23liShared", "forgebox?x=1", false)]
    #[case::client_id_with_a_space("Iv23li Shared", "forgebox", false)]
    fn the_shared_app_needs_a_client_id_and_a_slug(
        #[case] client_id: &str,
        #[case] slug: &str,
        #[case] available: bool,
    ) {
        assert_eq!(SharedApp::from_parts(client_id, slug).is_some(), available);
    }

    #[test]
    fn the_installation_page_is_the_apps() {
        let app = SharedApp::from_parts("Iv23liShared", "forgebox").unwrap();
        assert_eq!(
            app.install_url(),
            "https://github.com/apps/forgebox/installations/new"
        );
    }
}
