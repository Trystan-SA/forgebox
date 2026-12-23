use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use reqwest::header::{ACCEPT, CONTENT_LENGTH, CONTENT_TYPE, HeaderMap, HeaderValue};
use reqwest::redirect::Policy;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::error::Error;
use crate::secret::Secret;
use crate::token::app_token;

pub const API: &str = "https://api.github.com";
pub const LOGIN: &str = "https://github.com";

const TIMEOUT: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const PER_PAGE: usize = 100;
const MAX_PAGES: usize = 100;
const MAX_CODE_LEN: usize = 200;

const EXCHANGE: &str = "exchange the manifest code";
const INSTALLATIONS: &str = "list the app's installations";
const INSTALLATION_TOKEN: &str = "create an installation token";
const REPOSITORIES: &str = "list an installation's repositories";
const PULL_REQUEST: &str = "open a pull request";
const DEVICE_START: &str = "start the sign-in";
const DEVICE_POLL: &str = "check the sign-in";
const ACCOUNT: &str = "read the account";
const USER_INSTALLATIONS: &str = "list the person's installations";
const VERIFICATION_PREFIX: &str = "https://github.com/";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

#[must_use]
pub fn valid_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= MAX_CODE_LEN
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

#[derive(Debug, Clone, Deserialize)]
struct Owner {
    #[serde(default)]
    login: String,
}

#[derive(Debug, Clone, Deserialize)]
struct RawConversion {
    id: i64,
    slug: String,
    name: String,
    owner: Owner,
    client_id: String,
    client_secret: Secret,
    webhook_secret: Option<Secret>,
    pem: Secret,
    html_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversion {
    pub app_id: i64,
    pub slug: String,
    pub name: String,
    pub owner: String,
    pub client_id: String,
    pub html_url: String,
    pub client_secret: Secret,
    pub webhook_secret: Option<Secret>,
    pub pem: Secret,
}

impl From<RawConversion> for Conversion {
    fn from(raw: RawConversion) -> Self {
        Self {
            app_id: raw.id,
            slug: raw.slug,
            name: raw.name,
            owner: raw.owner.login,
            client_id: raw.client_id,
            html_url: raw.html_url,
            client_secret: raw.client_secret,
            webhook_secret: raw.webhook_secret,
            pem: raw.pem,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    pub name: String,
    pub address: String,
    pub private: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub device_code: Secret,
    pub user_code: String,
    pub verification_uri: String,
    pub interval: u64,
    pub expires_in: u64,
}

#[derive(Deserialize)]
struct RawDevice {
    device_code: Secret,
    user_code: String,
    verification_uri: String,
    interval: u64,
    expires_in: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sign {
    Pending,
    SlowDown,
    Expired,
    Denied,
    Token(Secret),
}

#[derive(Deserialize)]
struct RawSign {
    access_token: Option<Secret>,
    error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Account {
    pub id: i64,
    pub login: String,
}

#[derive(Deserialize)]
struct InstallationPage {
    installations: Vec<Installation>,
}

#[derive(Deserialize)]
struct Installation {
    id: u64,
    #[serde(default)]
    suspended_at: Option<String>,
}

#[derive(Deserialize)]
struct InstallationToken {
    token: Secret,
}

#[derive(Deserialize)]
struct RawRepository {
    full_name: String,
    clone_url: String,
    #[serde(default)]
    private: bool,
}

#[derive(Deserialize)]
struct RepositoryPage {
    repositories: Vec<RawRepository>,
}

#[derive(Debug, Clone, Copy)]
pub struct PullRequest<'a> {
    pub head: &'a str,
    pub base: &'a str,
    pub title: &'a str,
    pub body: &'a str,
}

#[derive(Deserialize)]
struct Opened {
    html_url: String,
}

#[must_use]
pub fn repository_of(address: &str) -> Option<&str> {
    let path = address.strip_prefix("https://github.com/")?;
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let part = |p: &str| {
        !p.is_empty()
            && p != "."
            && p != ".."
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    let (owner, name) = path.split_once('/')?;
    (part(owner) && part(name)).then_some(path)
}

fn transport(call: &'static str) -> impl FnOnce(reqwest::Error) -> Error {
    move |source| Error::Transport {
        call,
        source: source.without_url(),
    }
}

async fn decode<T: DeserializeOwned>(
    response: reqwest::Response,
    call: &'static str,
) -> Result<T, Error> {
    let body = response.bytes().await.map_err(transport(call))?;
    serde_json::from_slice(&body).map_err(|err| Error::Decode {
        call,
        category: err.classify(),
    })
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[derive(Debug, Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    login: String,
}

impl Client {
    pub fn new(base: &str) -> Result<Self, Error> {
        Self::with_timeout(base, TIMEOUT)
    }

    fn with_timeout(base: &str, timeout: Duration) -> Result<Self, Error> {
        let mut headers = HeaderMap::new();
        headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/vnd.github+json"),
        );
        headers.insert(
            "x-github-api-version",
            HeaderValue::from_static("2026-03-10"),
        );
        let http = reqwest::Client::builder()
            .user_agent("ForgeBox")
            .default_headers(headers)
            .timeout(timeout)
            .connect_timeout(CONNECT_TIMEOUT.min(timeout))
            .redirect(Policy::none())
            .build()
            .map_err(Error::Build)?;
        Ok(Self {
            http,
            base: base.trim_end_matches('/').to_owned(),
            login: LOGIN.to_owned(),
        })
    }

    #[must_use]
    pub fn with_login(mut self, login: &str) -> Self {
        login.trim_end_matches('/').clone_into(&mut self.login);
        self
    }

    pub async fn start_device(&self, client_id: &str) -> Result<Device, Error> {
        let response = self
            .login_post(
                "/login/device/code",
                &serde_json::json!({ "client_id": client_id }),
                DEVICE_START,
            )
            .await?;
        if response.status() != StatusCode::OK {
            return Err(Error::Status {
                call: DEVICE_START,
                status: response.status().as_u16(),
            });
        }
        let raw: RawDevice = decode(response, DEVICE_START).await?;
        if !raw.verification_uri.starts_with(VERIFICATION_PREFIX) {
            return Err(Error::Device);
        }
        Ok(Device {
            device_code: raw.device_code,
            user_code: raw.user_code,
            verification_uri: raw.verification_uri,
            interval: raw.interval,
            expires_in: raw.expires_in,
        })
    }

    pub async fn poll_device(&self, client_id: &str, device_code: &Secret) -> Result<Sign, Error> {
        let response = self
            .login_post(
                "/login/oauth/access_token",
                &serde_json::json!({
                    "client_id": client_id,
                    "device_code": device_code.expose(),
                    "grant_type": DEVICE_GRANT,
                }),
                DEVICE_POLL,
            )
            .await?;
        if response.status() != StatusCode::OK {
            return Err(Error::Status {
                call: DEVICE_POLL,
                status: response.status().as_u16(),
            });
        }
        let raw: RawSign = decode(response, DEVICE_POLL).await?;
        match (raw.access_token, raw.error.as_deref()) {
            (Some(token), _) => Ok(Sign::Token(token)),
            (None, Some("authorization_pending")) => Ok(Sign::Pending),
            (None, Some("slow_down")) => Ok(Sign::SlowDown),
            (None, Some("expired_token")) => Ok(Sign::Expired),
            (None, Some("access_denied")) => Ok(Sign::Denied),
            (None, _) => Err(Error::Device),
        }
    }

    pub async fn account(&self, token: &Secret) -> Result<Account, Error> {
        let response = self
            .http
            .get(format!("{}/user", self.base))
            .bearer_auth(token.expose())
            .send()
            .await
            .map_err(transport(ACCOUNT))?;
        if response.status() != StatusCode::OK {
            return Err(Error::Status {
                call: ACCOUNT,
                status: response.status().as_u16(),
            });
        }
        decode(response, ACCOUNT).await
    }

    pub async fn open_pull_request(
        &self,
        token: &Secret,
        repository: &str,
        pull: &PullRequest<'_>,
    ) -> Result<String, Error> {
        let body = serde_json::to_vec(&serde_json::json!({
            "head": pull.head,
            "base": pull.base,
            "title": pull.title,
            "body": pull.body,
        }))
        .map_err(|err| Error::Decode {
            call: PULL_REQUEST,
            category: err.classify(),
        })?;
        let response = self
            .http
            .post(format!("{}/repos/{repository}/pulls", self.base))
            .header(CONTENT_TYPE, "application/json")
            .bearer_auth(token.expose())
            .body(body)
            .send()
            .await
            .map_err(transport(PULL_REQUEST))?;
        if response.status() != StatusCode::CREATED {
            return Err(Error::Status {
                call: PULL_REQUEST,
                status: response.status().as_u16(),
            });
        }
        let opened: Opened = decode(response, PULL_REQUEST).await?;
        Ok(opened.html_url)
    }

    pub async fn user_repositories(&self, token: &Secret) -> Result<Vec<Repository>, Error> {
        let installations: Vec<Installation> = self
            .pages(
                USER_INSTALLATIONS,
                "/user/installations",
                token,
                |page: InstallationPage| page.installations,
            )
            .await?;
        let mut found = Vec::new();
        for installation in installations {
            if installation.suspended_at.is_some() {
                continue;
            }
            let repositories = self
                .pages(
                    REPOSITORIES,
                    &format!("/user/installations/{}/repositories", installation.id),
                    token,
                    |page: RepositoryPage| page.repositories,
                )
                .await?;
            found.extend(repositories.into_iter().map(|raw| Repository {
                name: raw.full_name,
                address: raw.clone_url,
                private: raw.private,
            }));
        }
        Ok(found)
    }

    async fn login_post(
        &self,
        path: &str,
        body: &serde_json::Value,
        call: &'static str,
    ) -> Result<reqwest::Response, Error> {
        let body = serde_json::to_vec(body).map_err(|err| Error::Decode {
            call,
            category: err.classify(),
        })?;
        self.http
            .post(format!("{}{path}", self.login))
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .map_err(transport(call))
    }

    pub async fn convert(&self, code: &str) -> Result<Conversion, Error> {
        if !valid_code(code) {
            return Err(Error::CodeRefused);
        }
        let response = self
            .http
            .post(format!("{}/app-manifests/{code}/conversions", self.base))
            .header(CONTENT_LENGTH, 0)
            .send()
            .await
            .map_err(transport(EXCHANGE))?;
        match response.status() {
            StatusCode::CREATED => decode::<RawConversion>(response, EXCHANGE)
                .await
                .map(Conversion::from),
            StatusCode::NOT_FOUND | StatusCode::UNPROCESSABLE_ENTITY => Err(Error::CodeRefused),
            status => Err(Error::Status {
                call: EXCHANGE,
                status: status.as_u16(),
            }),
        }
    }

    pub async fn repositories(
        &self,
        client_id: &str,
        pem: &Secret,
    ) -> Result<Vec<Repository>, Error> {
        let app = app_token(client_id, pem, now())?;
        let installations: Vec<Installation> = self
            .pages(INSTALLATIONS, "/app/installations", &app, |page| page)
            .await?;
        let mut found = Vec::new();
        for installation in installations {
            if installation.suspended_at.is_some() {
                continue;
            }
            let token = self.installation_token(&app, installation.id).await?;
            let repositories = self
                .pages(
                    REPOSITORIES,
                    "/installation/repositories",
                    &token,
                    |page: RepositoryPage| page.repositories,
                )
                .await?;
            found.extend(repositories.into_iter().map(|raw| Repository {
                name: raw.full_name,
                address: raw.clone_url,
                private: raw.private,
            }));
        }
        Ok(found)
    }

    async fn installation_token(&self, app: &Secret, installation: u64) -> Result<Secret, Error> {
        let response = self
            .http
            .post(format!(
                "{}/app/installations/{installation}/access_tokens",
                self.base
            ))
            .bearer_auth(app.expose())
            .header(CONTENT_LENGTH, 0)
            .send()
            .await
            .map_err(transport(INSTALLATION_TOKEN))?;
        if response.status() != StatusCode::CREATED {
            return Err(Error::Status {
                call: INSTALLATION_TOKEN,
                status: response.status().as_u16(),
            });
        }
        decode::<InstallationToken>(response, INSTALLATION_TOKEN)
            .await
            .map(|created| created.token)
    }

    async fn pages<T, P>(
        &self,
        call: &'static str,
        path: &str,
        bearer: &Secret,
        items: impl Fn(P) -> Vec<T>,
    ) -> Result<Vec<T>, Error>
    where
        P: DeserializeOwned,
    {
        let mut all = Vec::new();
        for page in 1..=MAX_PAGES {
            let response = self
                .http
                .get(format!(
                    "{}{path}?per_page={PER_PAGE}&page={page}",
                    self.base
                ))
                .bearer_auth(bearer.expose())
                .send()
                .await
                .map_err(transport(call))?;
            if response.status() != StatusCode::OK {
                return Err(Error::Status {
                    call,
                    status: response.status().as_u16(),
                });
            }
            let batch = items(decode(response, call).await?);
            let last = batch.len() < PER_PAGE;
            all.extend(batch);
            if last {
                return Ok(all);
            }
        }
        Err(Error::Endless {
            call,
            pages: MAX_PAGES,
        })
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::{Value, json};
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::token::tests::{test_key, verified_claims};

    const CODE: &str = "a1B2-c3_D4";

    fn conversion_body(webhook_secret: Value) -> Value {
        json!({
            "id": 4242,
            "slug": "forgebox-ab12cd",
            "node_id": "A_kwDO",
            "name": "ForgeBox-ab12cd",
            "owner": {"login": "acme", "id": 7},
            "client_id": "Iv23liClient",
            "client_secret": "client-secret-value",
            "webhook_secret": webhook_secret,
            "pem": "-----BEGIN RSA PRIVATE KEY-----\nkey-value\n-----END RSA PRIVATE KEY-----\n",
            "html_url": "https://github.com/apps/forgebox-ab12cd",
            "permissions": {"contents": "write"},
            "events": []
        })
    }

    fn client(server: &MockServer) -> Client {
        Client::new(&format!("{}/", server.uri())).unwrap()
    }

    #[rstest]
    #[case("https://github.com/acme/shop.git", Some("acme/shop"))]
    #[case("https://github.com/acme/shop.js/", Some("acme/shop.js"))]
    #[case("https://gitlab.com/acme/shop", None)]
    #[case("https://github.com/acme", None)]
    #[case("https://github.com/acme/shop/../x", None)]
    #[case("https://github.com/../shop", None)]
    fn a_github_address_names_its_repository(
        #[case] address: &str,
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(repository_of(address), expected);
    }

    const PULL: PullRequest<'static> = PullRequest {
        head: "forgebox/x",
        base: "main",
        title: "T",
        body: "B",
    };

    #[tokio::test]
    async fn a_pull_request_is_opened_and_its_address_answered() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/repos/acme/shop/pulls"))
            .and(header("authorization", "Bearer gho_x"))
            .and(wiremock::matchers::body_json(
                json!({"head": "forgebox/x", "base": "main", "title": "T", "body": "B"}),
            ))
            .respond_with(
                ResponseTemplate::new(201)
                    .set_body_json(json!({"html_url": "https://github.com/acme/shop/pull/7"})),
            )
            .expect(1)
            .mount(&server)
            .await;

        let url = client(&server)
            .open_pull_request(&Secret::new("gho_x"), "acme/shop", &PULL)
            .await
            .unwrap();

        assert_eq!(url, "https://github.com/acme/shop/pull/7");
    }

    #[tokio::test]
    async fn a_refused_pull_request_gives_the_status() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(403))
            .mount(&server)
            .await;

        let err = client(&server)
            .open_pull_request(&Secret::new("gho_x"), "acme/shop", &PULL)
            .await
            .unwrap_err();

        assert_eq!(
            err.to_string(),
            "GitHub answered 403 to open a pull request"
        );
    }

    fn repositories(from: usize, count: usize) -> Value {
        let list: Vec<Value> = (from..from + count)
            .map(|n| {
                json!({
                    "id": n,
                    "full_name": format!("acme/repo-{n}"),
                    "clone_url": format!("https://github.com/acme/repo-{n}.git"),
                    "private": n % 2 == 0,
                    "html_url": format!("https://github.com/acme/repo-{n}")
                })
            })
            .collect();
        json!({"total_count": 103, "repository_selection": "selected", "repositories": list})
    }

    async fn mount_token(server: &MockServer, installation: u64, token: &str) {
        Mock::given(method("POST"))
            .and(path(format!(
                "/app/installations/{installation}/access_tokens"
            )))
            .respond_with(ResponseTemplate::new(201).set_body_json(
                json!({"token": token, "expires_at": "2026-12-05T12:00:00Z", "permissions": {}}),
            ))
            .expect(1)
            .mount(server)
            .await;
    }

    async fn mount_repositories(server: &MockServer, token: &str, page: &str, body: Value) {
        Mock::given(method("GET"))
            .and(path("/installation/repositories"))
            .and(query_param("per_page", "100"))
            .and(query_param("page", page))
            .and(header("authorization", format!("Bearer {token}").as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .expect(1)
            .mount(server)
            .await;
    }

    async fn mount_installations(server: &MockServer, page: &str, body: Value) {
        Mock::given(method("GET"))
            .and(path("/app/installations"))
            .and(query_param("per_page", "100"))
            .and(query_param("page", page))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .expect(1)
            .mount(server)
            .await;
    }

    fn installation(id: u64, suspended: bool) -> Value {
        json!({
            "id": id,
            "account": {"login": "acme"},
            "repository_selection": "selected",
            "suspended_at": if suspended { json!("2026-01-01T00:00:00Z") } else { Value::Null },
            "suspended_by": Value::Null
        })
    }

    #[rstest]
    #[case("a1B2-c3_D4", true)]
    #[case("0", true)]
    #[case("", false)]
    #[case(" ", false)]
    #[case("abc def", false)]
    #[case("abc/def", false)]
    #[case("../installations", false)]
    #[case("abc?x=1", false)]
    #[case("abc#frag", false)]
    #[case("abc%2Fdef", false)]
    #[case("abc\n", false)]
    #[case("café", false)]
    #[case("abc.def", false)]
    fn code_is_letters_digits_dash_and_underscore(#[case] code: &str, #[case] valid: bool) {
        assert_eq!(valid_code(code), valid, "{code:?}");
    }

    #[test]
    fn code_has_a_length_limit() {
        assert!(valid_code(&"a".repeat(200)));
        assert!(!valid_code(&"a".repeat(201)));
    }

    #[rstest]
    #[case::with_webhook_secret(json!("hook-secret-value"), Some("hook-secret-value"))]
    #[case::without_webhook_secret(Value::Null, None)]
    #[tokio::test]
    async fn exchange_returns_the_app_and_its_secrets(
        #[case] webhook_secret: Value,
        #[case] expected: Option<&str>,
    ) {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(format!("/app-manifests/{CODE}/conversions")))
            .and(header("accept", "application/vnd.github+json"))
            .and(header("x-github-api-version", "2026-03-10"))
            .and(header("user-agent", "ForgeBox"))
            .respond_with(ResponseTemplate::new(201).set_body_json(conversion_body(webhook_secret)))
            .expect(1)
            .mount(&server)
            .await;

        let app = client(&server).convert(CODE).await.unwrap();

        assert_eq!(app.app_id, 4242);
        assert_eq!(app.slug, "forgebox-ab12cd");
        assert_eq!(app.name, "ForgeBox-ab12cd");
        assert_eq!(app.owner, "acme");
        assert_eq!(app.client_id, "Iv23liClient");
        assert_eq!(app.html_url, "https://github.com/apps/forgebox-ab12cd");
        assert_eq!(app.client_secret.expose(), "client-secret-value");
        assert!(app.pem.expose().contains("key-value"));
        assert_eq!(app.webhook_secret.as_ref().map(Secret::expose), expected);
        let requests = server.received_requests().await.unwrap();
        assert!(!requests[0].headers.contains_key("authorization"));
        let shown = format!("{app:?}");
        for secret in ["client-secret-value", "key-value", "hook-secret-value"] {
            assert!(!shown.contains(secret), "{shown}");
        }
    }

    #[rstest]
    #[case(404)]
    #[case(422)]
    #[tokio::test]
    async fn a_code_github_does_not_know_is_refused(#[case] status: u16) {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status))
            .mount(&server)
            .await;
        let refused = client(&server).convert(CODE).await;
        assert!(matches!(refused, Err(Error::CodeRefused)), "{refused:?}");
    }

    #[rstest]
    #[case(200)]
    #[case(401)]
    #[case(403)]
    #[case(500)]
    #[case(503)]
    #[tokio::test]
    async fn any_other_answer_to_the_exchange_is_an_error(#[case] status: u16) {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).set_body_json(conversion_body(Value::Null)))
            .mount(&server)
            .await;
        let failed = client(&server).convert(CODE).await;
        assert!(
            matches!(failed, Err(Error::Status { status: got, .. }) if got == status),
            "{failed:?}"
        );
    }

    #[tokio::test]
    async fn a_code_that_is_not_one_never_reaches_github() {
        let server = MockServer::start().await;
        let refused = client(&server).convert("../../user").await;
        assert!(matches!(refused, Err(Error::CodeRefused)));
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[rstest]
    #[case::not_json("<html>", "Syntax")]
    #[case::missing_fields(r#"{"id": 1}"#, "Data")]
    #[tokio::test]
    async fn an_answer_that_is_not_an_app_is_an_error(#[case] body: &str, #[case] category: &str) {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(201).set_body_string(body))
            .mount(&server)
            .await;
        let failed = client(&server).convert(CODE).await;
        let Err(err @ Error::Decode { .. }) = failed else {
            panic!("{failed:?}");
        };
        assert!(err.to_string().contains(category), "{err}");
    }

    #[tokio::test]
    async fn github_out_of_reach_is_a_transport_error_without_the_code() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        let failed = Client::new(&base).unwrap().convert(CODE).await;
        let Err(err @ Error::Transport { .. }) = failed else {
            panic!("{failed:?}");
        };
        let chain = format!("{err} / {:?}", std::error::Error::source(&err));
        assert!(!chain.contains(CODE), "{chain}");
    }

    #[tokio::test]
    async fn a_call_that_takes_too_long_is_abandoned() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(201)
                    .set_body_json(conversion_body(Value::Null))
                    .set_delay(Duration::from_secs(5)),
            )
            .mount(&server)
            .await;
        let client = Client::with_timeout(&server.uri(), Duration::from_millis(100)).unwrap();
        let failed = client.convert(CODE).await;
        assert!(matches!(failed, Err(Error::Transport { .. })), "{failed:?}");
    }

    #[tokio::test]
    async fn repositories_come_from_every_page_of_every_active_installation() {
        let server = MockServer::start().await;
        let mut first_page: Vec<Value> = (100..199).map(|id| installation(id, true)).collect();
        first_page.push(installation(1, false));
        mount_installations(&server, "1", Value::Array(first_page)).await;
        mount_installations(&server, "2", json!([installation(2, false)])).await;
        mount_token(&server, 1, "ghs_one").await;
        mount_token(&server, 2, "ghs_two").await;
        mount_repositories(&server, "ghs_one", "1", repositories(0, 100)).await;
        mount_repositories(&server, "ghs_one", "2", repositories(100, 3)).await;
        mount_repositories(&server, "ghs_two", "1", repositories(501, 1)).await;

        let before = now();
        let found = client(&server)
            .repositories("Iv23liClient", &test_key().pkcs1_pem)
            .await
            .unwrap();

        assert_eq!(found.len(), 104);
        assert_eq!(
            found[0],
            Repository {
                name: "acme/repo-0".to_owned(),
                address: "https://github.com/acme/repo-0.git".to_owned(),
                private: true,
            }
        );
        assert_eq!(found[102].name, "acme/repo-102");
        assert_eq!(found[103].name, "acme/repo-501");
        assert!(!found[103].private);

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 7, "suspended installations get no call");
        for request in &requests {
            assert_eq!(request.headers["user-agent"], "ForgeBox");
            assert_eq!(request.headers["x-github-api-version"], "2026-03-10");
        }
        let bearer = requests[0].headers["authorization"].to_str().unwrap();
        let claims = verified_claims(bearer.strip_prefix("Bearer ").unwrap());
        assert_eq!(claims["iss"], "Iv23liClient");
        let iat = claims["iat"].as_u64().unwrap();
        let exp = claims["exp"].as_u64().unwrap();
        assert_eq!(exp - iat, 600);
        assert!((before - 60..=now() - 60).contains(&iat), "{iat}");
        let token_request = requests
            .iter()
            .find(|r| r.url.path().ends_with("/access_tokens"))
            .unwrap();
        assert_eq!(token_request.headers["authorization"], bearer);
    }

    #[tokio::test]
    async fn an_app_without_installation_has_no_repository() {
        let server = MockServer::start().await;
        mount_installations(&server, "1", json!([])).await;
        let found = client(&server)
            .repositories("Iv23liClient", &test_key().pkcs8_pem)
            .await
            .unwrap();
        assert!(found.is_empty());
    }

    #[rstest]
    #[case::installations("/app/installations", "GET", 401)]
    #[case::installations_gone("/app/installations", "GET", 404)]
    #[case::token("/app/installations/1/access_tokens", "POST", 403)]
    #[case::token_ok_is_not_created("/app/installations/1/access_tokens", "POST", 200)]
    #[case::repositories("/installation/repositories", "GET", 500)]
    #[tokio::test]
    async fn an_error_from_github_stops_the_listing(
        #[case] failing: &str,
        #[case] verb: &str,
        #[case] status: u16,
    ) {
        let server = MockServer::start().await;
        Mock::given(method(verb))
            .and(path(failing))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({"message": "no"})))
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/app/installations"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([installation(1, false)])))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/app/installations/1/access_tokens"))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({"token": "ghs_one"})))
            .mount(&server)
            .await;

        let failed = client(&server)
            .repositories("Iv23liClient", &test_key().pkcs1_pem)
            .await;

        let Err(err @ Error::Status { status: got, .. }) = failed else {
            panic!("{failed:?}");
        };
        assert_eq!(got, status);
        assert!(!err.to_string().contains("ghs_one"));
    }

    #[tokio::test]
    async fn a_key_that_is_not_one_makes_no_call() {
        let server = MockServer::start().await;
        let failed = client(&server)
            .repositories("Iv23liClient", &Secret::new("not a key"))
            .await;
        assert!(matches!(failed, Err(Error::Key { .. })), "{failed:?}");
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn pages_that_never_end_are_an_error() {
        let server = MockServer::start().await;
        let full: Vec<Value> = (0..100).map(|id| installation(id, true)).collect();
        Mock::given(method("GET"))
            .and(path("/app/installations"))
            .respond_with(ResponseTemplate::new(200).set_body_json(Value::Array(full)))
            .mount(&server)
            .await;
        let failed = client(&server)
            .repositories("Iv23liClient", &test_key().pkcs1_pem)
            .await;
        assert!(
            matches!(failed, Err(Error::Endless { pages: 100, .. })),
            "{failed:?}"
        );
    }

    fn device_body() -> Value {
        json!({
            "device_code": "dev-code-value",
            "user_code": "WDJB-MJHT",
            "verification_uri": "https://github.com/login/device",
            "expires_in": 899,
            "interval": 5
        })
    }

    #[tokio::test]
    async fn the_sign_in_starts_with_the_client_id_only() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/login/device/code"))
            .and(header("accept", "application/json"))
            .and(wiremock::matchers::body_json(
                json!({"client_id": "Iv23liShared"}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(device_body()))
            .expect(1)
            .mount(&server)
            .await;

        let device = client(&server)
            .with_login(&server.uri())
            .start_device("Iv23liShared")
            .await
            .unwrap();

        assert_eq!(device.device_code.expose(), "dev-code-value");
        assert_eq!(device.user_code, "WDJB-MJHT");
        assert_eq!(device.verification_uri, "https://github.com/login/device");
        assert_eq!((device.interval, device.expires_in), (5, 899));
    }

    #[rstest]
    #[case::script("javascript:alert(1)")]
    #[case::another_host("https://evil.example/login/device")]
    #[case::look_alike("https://github.com.evil.example/login/device")]
    #[case::plain_http("http://github.com/login/device")]
    #[case::empty("")]
    #[tokio::test]
    async fn a_verification_address_outside_github_is_refused(#[case] address: &str) {
        let server = MockServer::start().await;
        let mut body = device_body();
        body["verification_uri"] = json!(address);
        Mock::given(method("POST"))
            .and(path("/login/device/code"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
        let failed = client(&server)
            .with_login(&server.uri())
            .start_device("Iv23liShared")
            .await;
        assert!(matches!(failed, Err(Error::Device)), "{failed:?}");
    }

    #[rstest]
    #[case::refused(404)]
    #[case::unavailable(503)]
    #[tokio::test]
    async fn a_sign_in_that_cannot_start_names_the_status_only(#[case] status: u16) {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/login/device/code"))
            .respond_with(ResponseTemplate::new(status).set_body_string("device_code secret"))
            .mount(&server)
            .await;
        let failed = client(&server)
            .with_login(&server.uri())
            .start_device("Iv23liShared")
            .await;
        let Err(err @ Error::Status { status: got, .. }) = failed else {
            panic!("{failed:?}");
        };
        assert_eq!(got, status);
        assert!(!err.to_string().contains("secret"));
    }

    #[rstest]
    #[case::pending(json!({"error": "authorization_pending"}), Sign::Pending)]
    #[case::slow_down(json!({"error": "slow_down", "interval": 10}), Sign::SlowDown)]
    #[case::expired(json!({"error": "expired_token"}), Sign::Expired)]
    #[case::denied(json!({"error": "access_denied"}), Sign::Denied)]
    #[case::token(
        json!({"access_token": "ghu_token", "token_type": "bearer", "scope": ""}),
        Sign::Token(Secret::new("ghu_token"))
    )]
    #[tokio::test]
    async fn the_sign_in_is_polled_with_the_device_code(
        #[case] answer: Value,
        #[case] expected: Sign,
    ) {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/login/oauth/access_token"))
            .and(header("accept", "application/json"))
            .and(wiremock::matchers::body_json(json!({
                "client_id": "Iv23liShared",
                "device_code": "dev-code-value",
                "grant_type": "urn:ietf:params:oauth:grant-type:device_code"
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer))
            .expect(1)
            .mount(&server)
            .await;

        let sign = client(&server)
            .with_login(&server.uri())
            .poll_device("Iv23liShared", &Secret::new("dev-code-value"))
            .await
            .unwrap();

        assert_eq!(sign, expected);
    }

    #[rstest]
    #[case("incorrect_device_code")]
    #[case("device_flow_disabled")]
    #[case("incorrect_client_credentials")]
    #[tokio::test]
    async fn any_other_answer_to_the_poll_is_a_refusal(#[case] error: &str) {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/login/oauth/access_token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"error": error})))
            .mount(&server)
            .await;
        let failed = client(&server)
            .with_login(&server.uri())
            .poll_device("Iv23liShared", &Secret::new("dev-code-value"))
            .await;
        let Err(err @ Error::Device) = failed else {
            panic!("{failed:?}");
        };
        assert!(!err.to_string().contains(error));
    }

    #[tokio::test]
    async fn the_account_is_read_with_the_token() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/user"))
            .and(header("authorization", "Bearer ghu_token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"id": 99, "login": "ana", "type": "User"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let account = client(&server)
            .account(&Secret::new("ghu_token"))
            .await
            .unwrap();
        assert_eq!(
            account,
            Account {
                id: 99,
                login: "ana".to_owned()
            }
        );
    }

    #[tokio::test]
    async fn the_repositories_of_a_person_come_from_every_unsuspended_installation() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/user/installations"))
            .and(query_param("per_page", "100"))
            .and(query_param("page", "1"))
            .and(header("authorization", "Bearer ghu_token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "total_count": 3,
                "installations": [installation(1, false), installation(2, true), installation(3, false)]
            })))
            .expect(1)
            .mount(&server)
            .await;
        for (id, from) in [(1, 1), (3, 10)] {
            Mock::given(method("GET"))
                .and(path(format!("/user/installations/{id}/repositories")))
                .and(query_param("page", "1"))
                .and(header("authorization", "Bearer ghu_token"))
                .respond_with(ResponseTemplate::new(200).set_body_json(repositories(from, 2)))
                .expect(1)
                .mount(&server)
                .await;
        }

        let found = client(&server)
            .user_repositories(&Secret::new("ghu_token"))
            .await
            .unwrap();

        let names: Vec<&str> = found.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            ["acme/repo-1", "acme/repo-2", "acme/repo-10", "acme/repo-11"]
        );
    }

    #[tokio::test]
    async fn a_token_github_refuses_fails_the_listing_without_showing_it() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/user/installations"))
            .respond_with(
                ResponseTemplate::new(401).set_body_json(json!({"message": "Bad credentials"})),
            )
            .mount(&server)
            .await;
        let failed = client(&server)
            .user_repositories(&Secret::new("ghu_token"))
            .await;
        let Err(err @ Error::Status { status: 401, .. }) = failed else {
            panic!("{failed:?}");
        };
        assert!(!err.to_string().contains("ghu_token"));
    }
}
