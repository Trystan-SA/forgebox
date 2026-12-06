use std::collections::HashSet;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use fb_crypto::SecretBox;
use fb_github::Secret;
use fb_storage::{Addition, GitHubApp};
use serde::{Deserialize, Serialize};

use super::status_body;
use crate::http::{ApiError, ApiResult, decode_body, json_response, nullable};
use crate::state::{AppState, Manager};

const NOT_FOUND: &str = "GitHub App not found";
const NO_KEY: &str = "encryption key not configured";
const CODE_REFUSED: &str = "GitHub did not accept this code";
const UPSTREAM: &str = "GitHub request failed";
const INSTALL_PATH: &str = "/installations/new";

#[derive(Serialize)]
struct AppView<'a> {
    id: &'a str,
    name: &'a str,
    slug: &'a str,
    owner: &'a str,
    url: &'a str,
    install_url: String,
    created_by: &'a str,
    created_at: DateTime<Utc>,
}

impl<'a> From<&'a GitHubApp> for AppView<'a> {
    fn from(app: &'a GitHubApp) -> Self {
        Self {
            id: &app.id,
            name: &app.name,
            slug: &app.slug,
            owner: &app.owner,
            url: &app.html_url,
            install_url: format!("{}{INSTALL_PATH}", app.html_url.trim_end_matches('/')),
            created_by: &app.created_by,
            created_at: app.created_at,
        }
    }
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct RepositoryView {
    name: String,
    repository: String,
    private: bool,
}

fn failed(err: &fb_storage::Error, message: &'static str) -> ApiError {
    tracing::error!(error = %err, "{message}");
    ApiError::internal(message)
}

fn secret_box(state: &AppState) -> Result<&SecretBox, ApiError> {
    state
        .deps
        .secret_box
        .as_deref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, NO_KEY))
}

fn seal(secret_box: &SecretBox, secret: &Secret) -> Result<String, ApiError> {
    secret_box
        .encrypt(secret.expose().as_bytes())
        .map_err(|err| {
            tracing::error!(error = %err, "encrypt GitHub App secrets");
            ApiError::internal("encrypt GitHub App secrets")
        })
}

fn open(secret_box: &SecretBox, app: &GitHubApp) -> Result<Secret, ApiError> {
    let refused = || ApiError::internal("failed to open GitHub App secrets");
    let plain = secret_box.decrypt(&app.pem_sealed).map_err(|err| {
        tracing::error!(error = %err, app = %app.name, "open GitHub App secrets");
        refused()
    })?;
    String::from_utf8(plain).map(Secret::new).map_err(|_| {
        tracing::error!(app = %app.name, "GitHub App private key is not text");
        refused()
    })
}

fn listed(mut repositories: Vec<RepositoryView>) -> Vec<RepositoryView> {
    repositories.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.repository.cmp(&b.repository))
    });
    let mut seen = HashSet::new();
    repositories.retain(|repository| seen.insert(repository.repository.clone()));
    repositories
}

pub(super) async fn list(State(state): State<AppState>, _manager: Manager) -> ApiResult {
    match state.deps.github_apps.list_github_apps().await {
        Ok(apps) => {
            let views: Vec<AppView<'_>> = apps.iter().map(AppView::from).collect();
            Ok(json_response(StatusCode::OK, &views))
        }
        Err(err) => Err(failed(&err, "failed to list GitHub Apps")),
    }
}

#[derive(Debug, Default, Deserialize)]
struct Connect {
    #[serde(default, deserialize_with = "nullable")]
    code: String,
}

pub(super) async fn create(
    State(state): State<AppState>,
    Manager(caller): Manager,
    body: Bytes,
) -> ApiResult {
    let secret_box = secret_box(&state)?;
    let req: Connect = decode_body(&body)?;
    let code = req.code.trim();
    if code.is_empty() {
        return Err(ApiError::bad_request("code is required"));
    }
    if !fb_github::valid_code(code) {
        return Err(ApiError::bad_request("code is not a GitHub manifest code"));
    }
    let conversion = match state.deps.github.convert(code).await {
        Ok(conversion) => conversion,
        Err(fb_github::Error::CodeRefused) => return Err(ApiError::bad_request(CODE_REFUSED)),
        Err(err) => {
            tracing::error!(error = %err, "exchange GitHub manifest code");
            return Err(ApiError::new(StatusCode::BAD_GATEWAY, UPSTREAM));
        }
    };
    let app = GitHubApp {
        id: uuid::Uuid::new_v4().to_string(),
        app_id: conversion.app_id,
        slug: conversion.slug,
        name: conversion.name,
        owner: conversion.owner,
        client_id: conversion.client_id,
        html_url: conversion.html_url,
        pem_sealed: seal(secret_box, &conversion.pem)?,
        client_secret_sealed: seal(secret_box, &conversion.client_secret)?,
        webhook_secret_sealed: conversion
            .webhook_secret
            .as_ref()
            .map(|secret| seal(secret_box, secret))
            .transpose()?
            .unwrap_or_default(),
        created_by: caller.user_id,
        created_at: Utc::now(),
    };
    match state.deps.github_apps.create_github_app(&app).await {
        Ok(Addition::Added) => Ok(json_response(StatusCode::CREATED, &AppView::from(&app))),
        Ok(Addition::Duplicate) => Err(ApiError::conflict("GitHub App already stored")),
        Err(err) => Err(failed(&err, "failed to store GitHub App")),
    }
}

pub(super) async fn remove(
    State(state): State<AppState>,
    _manager: Manager,
    Path(id): Path<String>,
) -> ApiResult {
    match state.deps.github_apps.delete_github_app(&id).await {
        Ok(true) => Ok(json_response(
            StatusCode::OK,
            &status_body(&[("status", "deleted")]),
        )),
        Ok(false) => Err(ApiError::not_found(NOT_FOUND)),
        Err(err) => Err(failed(&err, "failed to delete GitHub App")),
    }
}

pub(super) async fn repositories(State(state): State<AppState>, _manager: Manager) -> ApiResult {
    let apps = state
        .deps
        .github_apps
        .list_github_apps()
        .await
        .map_err(|err| failed(&err, "failed to list GitHub Apps"))?;
    let connections = state
        .deps
        .github_connections
        .list_github_connections()
        .await
        .map_err(|err| failed(&err, "failed to list GitHub connections"))?;
    if apps.is_empty() && connections.is_empty() {
        return Ok(json_response(StatusCode::OK, &Vec::<RepositoryView>::new()));
    }
    let secret_box = secret_box(&state)?;
    let mut found = Vec::new();
    for app in &apps {
        let pem = open(secret_box, app)?;
        let repositories = state
            .deps
            .github
            .repositories(&app.client_id, &pem)
            .await
            .map_err(|err| {
                tracing::error!(error = %err, app = %app.name, "list GitHub repositories");
                ApiError::new(
                    StatusCode::BAD_GATEWAY,
                    format!("{UPSTREAM} for {}", app.name),
                )
            })?;
        found.extend(repositories.into_iter().map(view));
    }
    for connection in &connections {
        let token = open_token(secret_box, connection)?;
        let repositories = state
            .deps
            .github
            .user_repositories(&token)
            .await
            .map_err(|err| {
                tracing::error!(
                    error = %err,
                    login = %connection.login,
                    "list GitHub repositories of a connection"
                );
                ApiError::new(
                    StatusCode::BAD_GATEWAY,
                    format!("{UPSTREAM} for {}", connection.login),
                )
            })?;
        found.extend(repositories.into_iter().map(view));
    }
    Ok(json_response(StatusCode::OK, &listed(found)))
}

fn view(repository: fb_github::Repository) -> RepositoryView {
    RepositoryView {
        name: repository.name,
        repository: repository.address,
        private: repository.private,
    }
}

fn open_token(
    secret_box: &SecretBox,
    connection: &fb_storage::GitHubConnection,
) -> Result<Secret, ApiError> {
    let refused = || ApiError::internal("failed to open the GitHub connection");
    let plain = secret_box
        .decrypt(&connection.token_sealed)
        .map_err(|err| {
            tracing::error!(error = %err, login = %connection.login, "open GitHub token");
            refused()
        })?;
    String::from_utf8(plain).map(Secret::new).map_err(|_| {
        tracing::error!(login = %connection.login, "GitHub token is not text");
        refused()
    })
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn view(name: &str, repository: &str) -> RepositoryView {
        RepositoryView {
            name: name.to_owned(),
            repository: repository.to_owned(),
            private: false,
        }
    }

    #[rstest]
    #[case::sorted_by_name(
        vec![("b/x", "https://h/b/x.git"), ("a/y", "https://h/a/y.git")],
        vec!["a/y", "b/x"]
    )]
    #[case::case_does_not_split_the_list(
        vec![("b/x", "https://h/b/x.git"), ("Acme/y", "https://h/Acme/y.git"), ("acme/a", "https://h/acme/a.git")],
        vec!["acme/a", "Acme/y", "b/x"]
    )]
    #[case::one_address_once(
        vec![("a/y", "https://h/a/y.git"), ("b/x", "https://h/b/x.git"), ("a/y", "https://h/a/y.git")],
        vec!["a/y", "b/x"]
    )]
    #[case::empty(vec![], vec![])]
    fn repositories_are_listed_by_name_without_repeating_an_address(
        #[case] given: Vec<(&str, &str)>,
        #[case] expected: Vec<&str>,
    ) {
        let given = given
            .into_iter()
            .map(|(name, repository)| view(name, repository))
            .collect();
        let names: Vec<String> = listed(given).into_iter().map(|r| r.name).collect();
        assert_eq!(names, expected);
    }

    #[rstest]
    #[case("https://github.com/apps/forgebox-ab12cd")]
    #[case("https://github.com/apps/forgebox-ab12cd/")]
    fn install_url_is_the_installation_page_of_the_app(#[case] html_url: &str) {
        let app = GitHubApp {
            id: "g1".to_owned(),
            app_id: 1,
            slug: "forgebox-ab12cd".to_owned(),
            name: "ForgeBox-ab12cd".to_owned(),
            owner: "acme".to_owned(),
            client_id: "Iv23liClient".to_owned(),
            html_url: html_url.to_owned(),
            pem_sealed: String::new(),
            client_secret_sealed: String::new(),
            webhook_secret_sealed: String::new(),
            created_by: "ana".to_owned(),
            created_at: Utc::now(),
        };
        assert_eq!(
            AppView::from(&app).install_url,
            "https://github.com/apps/forgebox-ab12cd/installations/new"
        );
    }
}
