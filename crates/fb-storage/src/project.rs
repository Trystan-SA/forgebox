use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::error::Result;
use crate::work::Removal;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub repository: String,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Addition {
    Added,
    Duplicate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RepositoryError {
    #[error("repository is required")]
    Missing,
    #[error("repository must be an https://, ssh:// or user@host:path address")]
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    address: String,
    name: String,
}

fn is_label(raw: &str) -> bool {
    !raw.is_empty()
        && !raw.starts_with('-')
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn is_host(raw: &str) -> bool {
    let (host, port) = raw
        .split_once(':')
        .map_or((raw, None), |(h, p)| (h, Some(p)));
    is_label(host)
        && port.is_none_or(|port| !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()))
}

fn is_login(raw: &str) -> bool {
    match raw.split_once('@') {
        Some((user, host)) => is_label(user) && is_host(host),
        None => is_host(raw),
    }
}

fn path_of(address: &str) -> Option<&str> {
    if let Some(rest) = address.strip_prefix("https://") {
        let (host, path) = rest.split_once('/')?;
        return is_host(host).then_some(path);
    }
    if let Some(rest) = address.strip_prefix("ssh://") {
        let (login, path) = rest.split_once('/')?;
        return is_login(login).then_some(path);
    }
    if address.contains("://") {
        return None;
    }
    let (login, path) = address.split_once(':')?;
    let (user, host) = login.split_once('@')?;
    (is_label(user) && is_label(host) && !path.starts_with('-')).then_some(path)
}

fn name_of(path: &str) -> Option<&str> {
    let last = path.trim_end_matches('/').rsplit('/').next()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    (!name.is_empty()).then_some(name)
}

impl Repository {
    pub fn parse(raw: &str) -> std::result::Result<Self, RepositoryError> {
        let address = raw.trim();
        if address.is_empty() {
            return Err(RepositoryError::Missing);
        }
        if address.starts_with('-')
            || address.contains("::")
            || address.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(RepositoryError::Refused);
        }
        let name = path_of(address)
            .and_then(name_of)
            .ok_or(RepositoryError::Refused)?;
        Ok(Self {
            address: address.to_owned(),
            name: name.to_owned(),
        })
    }

    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait ProjectStore: Send + Sync {
    async fn create_project(&self, project: &Project) -> Result<Addition>;

    async fn get_project(&self, id: &str) -> Result<Option<Project>>;

    async fn list_projects(&self) -> Result<Vec<Project>>;

    async fn delete_project(&self, id: &str) -> Result<Removal>;
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case("https://github.com/acme/shop.git", "shop")]
    #[case("https://github.com/acme/shop", "shop")]
    #[case("https://github.com/acme/shop/", "shop")]
    #[case("https://git.example.com:8443/team/sub/api.git", "api")]
    #[case("ssh://git@github.com/acme/shop.git", "shop")]
    #[case("ssh://git@example.com:2222/acme/shop.git", "shop")]
    #[case("ssh://example.com/acme/shop", "shop")]
    #[case("git@github.com:acme/shop.git", "shop")]
    #[case("deploy_1@git.example.com:shop", "shop")]
    #[case("  git@github.com:acme/shop.git\n", "shop")]
    fn a_network_address_is_accepted_and_names_the_project(#[case] raw: &str, #[case] name: &str) {
        let repository = Repository::parse(raw).unwrap();
        assert_eq!(repository.address(), raw.trim());
        assert_eq!(repository.name(), name);
    }

    #[rstest]
    #[case("")]
    #[case("   ")]
    #[case("\t\n")]
    fn an_empty_address_is_missing(#[case] raw: &str) {
        assert_eq!(Repository::parse(raw), Err(RepositoryError::Missing));
    }

    #[rstest]
    #[case("http://github.com/acme/shop.git")]
    #[case("file:///srv/git/shop.git")]
    #[case("git://github.com/acme/shop.git")]
    #[case("HTTPS://github.com/acme/shop.git")]
    #[case("ext::sh -c 'id'")]
    #[case("ext::id")]
    #[case("git@ext::id")]
    #[case("/srv/git/shop.git")]
    #[case("./shop")]
    #[case("../shop")]
    #[case("shop")]
    #[case("C:\\repos\\shop")]
    #[case("github.com:acme/shop.git")]
    #[case("-oProxyCommand=id")]
    #[case("--upload-pack=id")]
    #[case("ssh://-oProxyCommand=id/acme/shop")]
    #[case("ssh://git@-oProxyCommand=id/acme/shop")]
    #[case("-git@github.com:acme/shop.git")]
    #[case("git@-github.com:acme/shop.git")]
    #[case("git@github.com:-acme")]
    #[case("https://github.com/acme/my shop.git")]
    #[case("https://github.com/acme/shop.git\u{0}")]
    #[case("https://github.com/acme/\u{7}shop.git")]
    #[case("https://token@github.com/acme/shop.git")]
    #[case("https://user:secret@github.com/acme/shop.git")]
    #[case("https://github.com")]
    #[case("https://github.com/")]
    #[case("https://github.com/.git")]
    #[case("https:///acme/shop.git")]
    #[case("https://github.com:port/acme/shop.git")]
    #[case("git@github.com:")]
    #[case("@github.com:acme/shop.git")]
    #[case("git@:acme/shop.git")]
    fn anything_else_is_refused(#[case] raw: &str) {
        assert_eq!(
            Repository::parse(raw),
            Err(RepositoryError::Refused),
            "{raw}"
        );
    }

    #[test]
    fn the_refusal_says_what_is_accepted() {
        assert_eq!(
            RepositoryError::Missing.to_string(),
            "repository is required"
        );
        assert_eq!(
            RepositoryError::Refused.to_string(),
            "repository must be an https://, ssh:// or user@host:path address"
        );
    }
}
