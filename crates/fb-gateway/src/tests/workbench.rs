use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::response::IntoResponse;
use axum::routing::any;
use chrono::Utc;
use fb_crypto::SecretBox;
use fb_engine::terminals::AttachError;
use fb_engine::workbench::StartError;
use fb_storage::workbench::Session;
use fb_storage::{Place, Unit};
use fb_workbench::{Activity, Agent, Kind, State};
use rstest::rstest;
use serde_json::{Value, json};

use super::fakes::{FakeWorkbench, Options, Reply, TestApp};

const ME: &str = "authenticated-user";
const BEARER: &str = "Bearer anything";

fn unit(id: &str, place: Place, holder: &str) -> Unit {
    let now = Utc::now();
    Unit {
        id: id.to_owned(),
        project_id: "p1".into(),
        title: format!("title of {id}"),
        request: String::new(),
        branch: String::new(),
        place,
        holder: holder.to_owned(),
        factory_id: String::new(),
        line_id: String::new(),
        node_id: String::new(),
        state: None,
        reason: String::new(),
        created_by: holder.to_owned(),
        created_at: now,
        updated_at: now,
    }
}

fn session(state: State) -> Session {
    let mut session = Session::starting("s1", "u1", Agent::Copilot, ME, Utc::now());
    session.state = state;
    session.step = state.step();
    session.sandbox_id = "box-1".into();
    if state == State::Ready {
        session.preview_port = Some(3000);
    }
    session
}

fn app_with(units: Vec<Unit>, workbench: Option<Arc<FakeWorkbench>>) -> TestApp {
    let app = TestApp::with(Options {
        secret_box: Some(Arc::new(SecretBox::new(&[7u8; 32]).unwrap())),
        workbench: workbench.map(|w| w as Arc<dyn crate::ports::WorkbenchApi>),
        ..Options::default()
    });
    app.work.lock().units = units;
    app
}

async fn call(app: &TestApp, method: Method, path: &str, body: Option<Value>) -> Reply {
    let body = body.map(|b| b.to_string());
    app.request(method, path, Some(BEARER), body.as_deref())
        .await
}

#[tokio::test]
async fn starting_a_session_answers_201_with_the_session_in_boot() {
    let fake = Arc::new(FakeWorkbench::default());
    let app = app_with(vec![unit("u1", Place::Workbench, ME)], Some(fake.clone()));

    let reply = call(&app, Method::POST, "/api/v1/units/u1/session", None).await;

    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    let body = reply.json();
    assert_eq!(body["unit_id"], "u1");
    assert_eq!(body["agent"], "copilot");
    assert_eq!(body["state"], "starting");
    assert_eq!(body["step"], "boot");
    assert_eq!(body["reason"], "");
    assert_eq!(body["preview_url"], "");
    assert_eq!(
        *fake.started.lock().unwrap(),
        vec![("u1".to_owned(), ME.to_owned(), Agent::Copilot)]
    );
}

#[tokio::test]
async fn the_agent_may_be_named_in_the_body() {
    let fake = Arc::new(FakeWorkbench::default());
    let app = app_with(vec![unit("u1", Place::Workbench, ME)], Some(fake.clone()));
    let reply = call(
        &app,
        Method::POST,
        "/api/v1/units/u1/session",
        Some(json!({"agent": "copilot"})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED);
}

#[rstest]
#[case::starting(State::Starting, "▸ Boot: creating the sandbox\n")]
#[case::cloning(State::Cloning, "▸ Boot: creating the sandbox\n")]
#[case::installing(State::Installing, "▸ Boot: creating the sandbox\n")]
#[case::launching(State::Launching, "▸ Boot: creating the sandbox\n")]
#[case::ready(State::Ready, "")]
#[case::failed(State::Failed, "")]
#[case::stopped(State::Stopped, "")]
#[tokio::test]
async fn the_log_of_the_start_is_sent_only_while_the_session_starts(
    #[case] state: State,
    #[case] expected: &str,
) {
    let fake = FakeWorkbench::with(session(state));
    *fake.boot_log.lock().unwrap() = "▸ Boot: creating the sandbox\n".to_owned();
    let app = app_with(vec![unit("u1", Place::Workbench, ME)], Some(fake));

    let reply = call(&app, Method::GET, "/api/v1/units/u1/session", None).await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(reply.json()["log"], expected);
}

#[tokio::test]
async fn a_preview_of_a_factory_unit_answers_201_and_its_port_is_reachable() {
    let fake = Arc::new(FakeWorkbench::default());
    let app = app_with(vec![unit("u1", Place::Factory, "")], Some(fake));

    let reply = call(&app, Method::POST, "/api/v1/units/u1/preview", None).await;

    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    assert_eq!(reply.json()["purpose"], "preview");
}

#[rstest]
#[case::missing_unit(vec![], None, StatusCode::NOT_FOUND)]
#[case::someone_elses_workbench(vec![unit("u1", Place::Workbench, "bob")], None, StatusCode::NOT_FOUND)]
#[case::no_changes(vec![unit("u1", Place::Factory, "")], Some(StartError::NoChanges), StatusCode::CONFLICT)]
#[case::on_a_workbench(vec![unit("u1", Place::Workbench, ME)], Some(StartError::NotInFactory), StatusCode::CONFLICT)]
#[tokio::test]
async fn a_preview_is_refused(
    #[case] units: Vec<Unit>,
    #[case] error: Option<StartError>,
    #[case] status: StatusCode,
) {
    let fake = Arc::new(FakeWorkbench::default());
    *fake.start_error.lock().unwrap() = error;
    let app = app_with(units, Some(fake));

    let reply = call(&app, Method::POST, "/api/v1/units/u1/preview", None).await;

    assert_eq!(reply.status, status, "{}", reply.text());
}

#[rstest]
#[case::missing_unit(vec![], json!({}), StatusCode::NOT_FOUND)]
#[case::someone_elses_workbench(vec![unit("u1", Place::Workbench, "bob")], json!({}), StatusCode::NOT_FOUND)]
#[case::in_a_factory(vec![unit("u1", Place::Factory, "")], json!({}), StatusCode::CONFLICT)]
#[case::unknown_agent(vec![unit("u1", Place::Workbench, ME)], json!({"agent": "codex"}), StatusCode::BAD_REQUEST)]
#[case::missing_unit_before_agent(vec![], json!({"agent": "codex"}), StatusCode::NOT_FOUND)]
#[case::factory_before_agent(vec![unit("u1", Place::Factory, "")], json!({"agent": "codex"}), StatusCode::CONFLICT)]
#[tokio::test]
async fn a_start_is_refused_in_the_order_of_the_spec(
    #[case] units: Vec<Unit>,
    #[case] body: Value,
    #[case] status: StatusCode,
) {
    let fake = Arc::new(FakeWorkbench::default());
    let app = app_with(units, Some(fake.clone()));

    let reply = call(&app, Method::POST, "/api/v1/units/u1/session", Some(body)).await;

    assert_eq!(reply.status, status, "{}", reply.text());
    assert!(fake.started.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_start_without_a_connection_or_with_an_active_session_is_a_conflict() {
    for error in [
        StartError::NoConnection(Agent::Copilot),
        StartError::Active(Box::new(session(State::Cloning))),
    ] {
        let fake = Arc::new(FakeWorkbench::default());
        *fake.start_error.lock().unwrap() = Some(error);
        let app = app_with(vec![unit("u1", Place::Workbench, ME)], Some(fake));
        let reply = call(&app, Method::POST, "/api/v1/units/u1/session", None).await;
        assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.text());
    }
}

#[tokio::test]
async fn a_start_without_a_connection_says_that_github_is_to_connect() {
    let fake = Arc::new(FakeWorkbench::default());
    *fake.start_error.lock().unwrap() = Some(StartError::NoConnection(Agent::Copilot));
    let app = app_with(vec![unit("u1", Place::Workbench, ME)], Some(fake));
    let reply = call(&app, Method::POST, "/api/v1/units/u1/session", None).await;
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.text());
    assert!(
        reply
            .text()
            .contains("no GitHub connection for copilot: connect GitHub in Settings, under GitHub"),
        "{}",
        reply.text()
    );
}

fn ready_with_terminals() -> (TestApp, Arc<FakeWorkbench>) {
    let fake = FakeWorkbench::with(session(State::Ready));
    fake.terminals
        .lock()
        .unwrap()
        .push(fb_engine::terminals::Info {
            id: "t0".into(),
            kind: Kind::Shell,
            activity: Activity::Working,
            command: String::new(),
        });
    let app = app_with(vec![unit("u1", Place::Workbench, ME)], Some(fake.clone()));
    (app, fake)
}

#[tokio::test]
async fn the_terminals_of_a_ready_session_are_listed_with_their_activity_and_the_kinds() {
    let (app, _) = ready_with_terminals();

    let reply = call(
        &app,
        Method::GET,
        "/api/v1/units/u1/session/terminals",
        None,
    )
    .await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(
        reply.json(),
        json!({
            "terminals": [{"id": "t0", "kind": "shell", "activity": "working", "command": ""}],
            "kinds": [
                {"kind": "shell", "connected": true},
                {"kind": "copilot", "connected": true},
                {"kind": "claude", "connected": false}
            ]
        })
    );
}

#[rstest]
#[case::starting(State::Starting)]
#[case::installing(State::Installing)]
#[case::failed(State::Failed)]
#[case::stopped(State::Stopped)]
#[tokio::test]
async fn only_a_ready_session_has_terminals(#[case] state: State) {
    let fake = FakeWorkbench::with(session(state));
    let app = app_with(vec![unit("u1", Place::Workbench, ME)], Some(fake));
    for method in [Method::GET, Method::POST] {
        let reply = call(&app, method, "/api/v1/units/u1/session/terminals", None).await;
        assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.text());
    }
}

#[rstest]
#[case::no_session(None)]
#[case::someone_elses_workbench(Some("bob"))]
#[tokio::test]
async fn a_unit_without_a_session_or_on_another_workbench_has_no_terminals(
    #[case] holder: Option<&str>,
) {
    let fake = Arc::new(FakeWorkbench::default());
    let app = app_with(
        vec![unit("u1", Place::Workbench, holder.unwrap_or(ME))],
        Some(fake),
    );
    let reply = call(
        &app,
        Method::GET,
        "/api/v1/units/u1/session/terminals",
        None,
    )
    .await;
    assert!(
        reply.status == StatusCode::NOT_FOUND,
        "{} {}",
        reply.status,
        reply.text()
    );
}

#[rstest]
#[case::default_is_the_agent(None, Kind::Agent(Agent::Copilot))]
#[case::a_shell(Some("shell"), Kind::Shell)]
#[case::the_agent(Some("copilot"), Kind::Agent(Agent::Copilot))]
#[case::claude_even_when_not_signed_in(Some("claude"), Kind::Agent(Agent::Claude))]
#[tokio::test]
async fn opening_a_terminal_answers_201_with_it(#[case] kind: Option<&str>, #[case] opened: Kind) {
    let (app, fake) = ready_with_terminals();
    let body = kind.map(|kind| json!({ "kind": kind }));

    let reply = call(
        &app,
        Method::POST,
        "/api/v1/units/u1/session/terminals",
        body,
    )
    .await;

    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    assert_eq!(reply.json()["kind"], opened.as_str());
    assert_eq!(reply.json()["activity"], "waiting");
    assert_eq!(*fake.opened.lock().unwrap(), vec![opened]);
}

#[rstest]
#[case("codex")]
#[case("bash")]
#[tokio::test]
async fn a_kind_the_session_does_not_offer_is_refused(#[case] kind: &str) {
    let (app, fake) = ready_with_terminals();
    let reply = call(
        &app,
        Method::POST,
        "/api/v1/units/u1/session/terminals",
        Some(json!({ "kind": kind })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.text());
    assert!(fake.opened.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_agent_terminal_without_a_connection_says_that_github_is_to_connect() {
    let (app, fake) = ready_with_terminals();
    *fake.open_error.lock().unwrap() = Some(AttachError::NoConnection);

    let reply = call(
        &app,
        Method::POST,
        "/api/v1/units/u1/session/terminals",
        None,
    )
    .await;

    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.text());
    assert!(
        reply
            .text()
            .contains("no GitHub connection for copilot: connect GitHub in Settings, under GitHub"),
        "{}",
        reply.text()
    );
}

#[tokio::test]
async fn closing_a_terminal_answers_200_then_404() {
    let (app, fake) = ready_with_terminals();

    let first = call(
        &app,
        Method::DELETE,
        "/api/v1/units/u1/session/terminals/t0",
        None,
    )
    .await;
    let second = call(
        &app,
        Method::DELETE,
        "/api/v1/units/u1/session/terminals/t0",
        None,
    )
    .await;

    assert_eq!(first.status, StatusCode::OK, "{}", first.text());
    assert_eq!(second.status, StatusCode::NOT_FOUND, "{}", second.text());
    assert!(fake.terminals.lock().unwrap().is_empty());
}

#[tokio::test]
async fn without_the_workbench_the_routes_answer_503() {
    let app = app_with(vec![unit("u1", Place::Workbench, ME)], None);
    for method in [Method::POST, Method::GET, Method::DELETE] {
        let reply = call(&app, method, "/api/v1/units/u1/session", None).await;
        assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    }
}

#[tokio::test]
async fn reading_a_session_returns_it_or_404() {
    let fake = FakeWorkbench::with(session(State::Installing));
    let app = app_with(
        vec![
            unit("u1", Place::Workbench, ME),
            unit("u2", Place::Workbench, ME),
            unit("u3", Place::Workbench, "bob"),
        ],
        Some(fake),
    );

    let found = call(&app, Method::GET, "/api/v1/units/u1/session", None).await;
    assert_eq!(found.status, StatusCode::OK);
    assert_eq!(found.json()["state"], "installing");
    assert_eq!(found.json()["step"], "install");
    assert_eq!(found.json()["preview_url"], "");

    let none = call(&app, Method::GET, "/api/v1/units/u2/session", None).await;
    assert_eq!(none.status, StatusCode::NOT_FOUND);
    let theirs = call(&app, Method::GET, "/api/v1/units/u3/session", None).await;
    assert_eq!(theirs.status, StatusCode::NOT_FOUND);
    let unknown = call(&app, Method::GET, "/api/v1/units/nope/session", None).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_ready_session_with_a_port_carries_a_preview_url_with_a_token_in_its_path() {
    let fake = FakeWorkbench::with(session(State::Ready));
    let app = app_with(vec![unit("u1", Place::Workbench, ME)], Some(fake));

    let reply = call(&app, Method::GET, "/api/v1/units/u1/session", None).await;

    let url = reply.json()["preview_url"].as_str().unwrap().to_owned();
    let token = url
        .strip_prefix("/api/v1/workbench/sessions/s1/preview/~")
        .and_then(|rest| rest.strip_suffix('/'))
        .unwrap();
    assert!(!token.is_empty());
    assert!(!url.contains('?'));
    assert_eq!(reply.json()["preview_port"], 3000);
}

#[tokio::test]
async fn a_ready_session_without_a_port_has_no_preview_url() {
    let mut ready = session(State::Ready);
    ready.preview_port = None;
    let app = app_with(
        vec![unit("u1", Place::Workbench, ME)],
        Some(FakeWorkbench::with(ready)),
    );
    let reply = call(&app, Method::GET, "/api/v1/units/u1/session", None).await;
    assert_eq!(reply.json()["preview_url"], "");
}

#[tokio::test]
async fn stopping_answers_the_stopped_session() {
    let fake = FakeWorkbench::with(session(State::Ready));
    let app = app_with(vec![unit("u1", Place::Workbench, ME)], Some(fake));

    let reply = call(&app, Method::DELETE, "/api/v1/units/u1/session", None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(reply.json()["state"], "stopped");

    let again = call(&app, Method::DELETE, "/api/v1/units/u1/session", None).await;
    assert_eq!(again.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn stopping_on_another_workbench_or_an_unknown_unit_is_404() {
    let fake = FakeWorkbench::with(session(State::Ready));
    let app = app_with(vec![unit("u1", Place::Workbench, "bob")], Some(fake));
    for path in ["/api/v1/units/u1/session", "/api/v1/units/nope/session"] {
        let reply = call(&app, Method::DELETE, path, None).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn deleting_a_worker_answers_deleted_and_asks_the_workbench() {
    let fake = FakeWorkbench::with(session(State::Ready));
    let app = app_with(vec![unit("u1", Place::Workbench, ME)], Some(fake.clone()));

    let reply = call(&app, Method::DELETE, "/api/v1/units/u1", None).await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(reply.json()["status"], "deleted");
    assert_eq!(*fake.deleted.lock().unwrap(), vec!["u1".to_string()]);
}

#[rstest]
#[case::another_workbench("u1", "bob", None, StatusCode::NOT_FOUND)]
#[case::unknown_unit("nope", ME, None, StatusCode::NOT_FOUND)]
#[case::moved_since(
    "u1",
    ME,
    Some(fb_engine::workbench::DeleteError::NotOnWorkbench),
    StatusCode::CONFLICT
)]
#[case::sandbox_still_held(
    "u1",
    ME,
    Some(fb_engine::workbench::DeleteError::SandboxHeld),
    StatusCode::CONFLICT
)]
#[tokio::test]
async fn deleting_a_worker_that_cannot_be_deleted_changes_nothing(
    #[case] id: &str,
    #[case] holder: &str,
    #[case] error: Option<fb_engine::workbench::DeleteError>,
    #[case] expected: StatusCode,
) {
    let fake = FakeWorkbench::with(session(State::Ready));
    *fake.delete_error.lock().unwrap() = error;
    let app = app_with(
        vec![unit("u1", Place::Workbench, holder)],
        Some(fake.clone()),
    );

    let reply = call(&app, Method::DELETE, &format!("/api/v1/units/{id}"), None).await;

    assert_eq!(reply.status, expected, "{}", reply.text());
    assert!(fake.deleted.lock().unwrap().is_empty());
}

async fn upstream() -> SocketAddr {
    let router = Router::new().fallback(any(|request: Request<Body>| async move {
        let (parts, body) = request.into_parts();
        let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        if parts.uri.path() == "/headers" {
            return (
                StatusCode::OK,
                [
                    ("clear-site-data", "\"storage\""),
                    ("strict-transport-security", "max-age=31536000"),
                    ("alt-svc", "h3=\":443\""),
                    ("x-kept", "yes"),
                ],
                "ok",
            )
                .into_response();
        }
        if parts.uri.path().contains("%3F") {
            return (StatusCode::OK, parts.uri.to_string()).into_response();
        }
        if parts.uri.path() == "/csp" {
            return (
                StatusCode::OK,
                [
                    ("content-security-policy", "default-src 'self'"),
                    ("referrer-policy", "unsafe-url"),
                ],
                "ok",
            )
                .into_response();
        }
        if parts.uri.path() == "/big" {
            return (
                StatusCode::OK,
                [("x-upstream", "yes")],
                "x".repeat(crate::routes::preview::MAX_BODY + 1),
            )
                .into_response();
        }
        let headers: Vec<String> = parts
            .headers
            .keys()
            .map(|k| k.as_str().to_owned())
            .collect();
        (
            StatusCode::CREATED,
            [("x-upstream", "yes"), ("set-cookie", "project=1")],
            json!({
                "method": parts.method.as_str(),
                "uri": parts.uri.to_string(),
                "body": String::from_utf8_lossy(&bytes),
                "headers": headers,
            })
            .to_string(),
        )
            .into_response()
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    addr
}

async fn previewing(state: State, holder: &str) -> (TestApp, Arc<FakeWorkbench>) {
    let fake = FakeWorkbench::with(session(state));
    *fake.address.lock().unwrap() = Some(upstream().await);
    let app = app_with(
        vec![unit("u1", Place::Workbench, holder)],
        Some(fake.clone()),
    );
    (app, fake)
}

async fn access_url(app: &TestApp) -> String {
    let reply = call(app, Method::GET, "/api/v1/units/u1/session", None).await;
    reply.json()["preview_url"].as_str().unwrap().to_owned()
}

fn raw(method: Method, uri: &str, headers: &[(&str, &str)], body: &str) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    builder.body(Body::from(body.to_owned())).unwrap()
}

#[rstest]
#[case::a_factory_unit(Place::Factory, "", StatusCode::CREATED)]
#[case::a_unit_taken_away(Place::Workbench, "bob", StatusCode::NOT_FOUND)]
#[tokio::test]
async fn a_preview_session_is_served_only_while_its_unit_is_in_a_factory(
    #[case] place: Place,
    #[case] holder: &str,
    #[case] status: StatusCode,
) {
    let mut preview = session(State::Ready);
    preview.purpose = fb_workbench::Purpose::Preview;
    let fake = FakeWorkbench::with(preview);
    *fake.address.lock().unwrap() = Some(upstream().await);
    let app = app_with(vec![unit("u1", place, holder)], Some(fake));

    let reply = call(
        &app,
        Method::GET,
        "/api/v1/workbench/sessions/s1/preview/",
        None,
    )
    .await;

    assert_eq!(reply.status, status, "{}", reply.text());
}

#[tokio::test]
async fn the_preview_needs_credentials() {
    let (app, _) = previewing(State::Ready, ME).await;
    let reply = app
        .send(raw(
            Method::GET,
            "/api/v1/workbench/sessions/s1/preview/",
            &[],
            "",
        ))
        .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        reply.error(),
        "invalid token: the preview needs a bearer token or a preview token in its path"
    );
}

#[tokio::test]
async fn a_bearer_request_is_forwarded_without_the_callers_credentials() {
    let (app, _) = previewing(State::Ready, ME).await;

    let reply = app
        .send(raw(
            Method::POST,
            "/api/v1/workbench/sessions/s1/preview/api/items?page=2",
            &[
                ("authorization", BEARER),
                ("cookie", "fb_preview=x; theirs=1"),
                ("x-custom", "kept"),
            ],
            "payload",
        ))
        .await;

    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    assert_eq!(reply.headers["x-upstream"], "yes");
    assert!(reply.headers.get("set-cookie").is_none());
    let seen = reply.json();
    assert_eq!(seen["method"], "POST");
    assert_eq!(seen["uri"], "/api/items?page=2");
    assert_eq!(seen["body"], "payload");
    let headers: Vec<&str> = seen["headers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h.as_str().unwrap())
        .collect();
    assert!(headers.contains(&"x-custom"));
    for removed in ["authorization", "cookie"] {
        assert!(!headers.contains(&removed), "{removed} in {headers:?}");
    }
}

#[tokio::test]
async fn the_project_cannot_set_cookies_on_the_gateways_origin() {
    let (app, _) = previewing(State::Ready, ME).await;
    let reply = app
        .send(raw(
            Method::GET,
            "/api/v1/workbench/sessions/s1/preview/",
            &[("authorization", BEARER)],
            "",
        ))
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    assert!(reply.headers.get("set-cookie").is_none());
}

#[tokio::test]
async fn a_response_larger_than_the_cap_is_502() {
    let (app, _) = previewing(State::Ready, ME).await;
    let reply = app
        .send(raw(
            Method::GET,
            "/api/v1/workbench/sessions/s1/preview/big",
            &[("authorization", BEARER)],
            "",
        ))
        .await;
    assert_eq!(reply.status, StatusCode::BAD_GATEWAY);
}

#[tokio::test]
async fn the_root_of_the_preview_is_forwarded_as_slash() {
    let (app, _) = previewing(State::Ready, ME).await;
    for uri in [
        "/api/v1/workbench/sessions/s1/preview",
        "/api/v1/workbench/sessions/s1/preview/",
    ] {
        let reply = app
            .send(raw(Method::GET, uri, &[("authorization", BEARER)], ""))
            .await;
        assert_eq!(reply.json()["uri"], "/", "{uri}");
    }
}

#[tokio::test]
async fn a_token_in_the_path_is_checked_stripped_and_forwarded() {
    let (app, _) = previewing(State::Ready, ME).await;
    let url = access_url(&app).await;

    let served = app
        .send(raw(Method::GET, &format!("{url}index.html?x=1"), &[], ""))
        .await;

    assert_eq!(served.status, StatusCode::CREATED, "{}", served.text());
    assert_eq!(served.json()["uri"], "/index.html?x=1");
    assert!(served.headers.get("set-cookie").is_none());
}

#[tokio::test]
async fn the_root_with_a_token_is_forwarded_as_slash() {
    let (app, _) = previewing(State::Ready, ME).await;
    let url = access_url(&app).await;
    let bare = url.trim_end_matches('/');
    for uri in [bare, url.as_str()] {
        let served = app.send(raw(Method::GET, uri, &[], "")).await;
        assert_eq!(served.status, StatusCode::CREATED, "{uri}");
        assert_eq!(served.json()["uri"], "/");
    }
}

#[tokio::test]
async fn every_answer_is_sandboxed_and_keeps_the_token_out_of_referers() {
    let (app, _) = previewing(State::Ready, ME).await;
    let reply = app
        .send(raw(
            Method::GET,
            "/api/v1/workbench/sessions/s1/preview/",
            &[("authorization", BEARER)],
            "",
        ))
        .await;
    assert_eq!(
        reply.headers["content-security-policy"],
        "sandbox allow-scripts allow-forms"
    );
    assert_eq!(reply.headers["referrer-policy"], "no-referrer");
    assert_eq!(reply.headers["access-control-allow-origin"], "*");
}

#[tokio::test]
async fn the_project_cannot_wipe_the_gateways_storage_or_pin_its_transport() {
    let (app, _) = previewing(State::Ready, ME).await;
    let reply = app
        .send(raw(
            Method::GET,
            "/api/v1/workbench/sessions/s1/preview/headers",
            &[("authorization", BEARER)],
            "",
        ))
        .await;
    assert_eq!(reply.headers["x-kept"], "yes");
    for dropped in ["clear-site-data", "strict-transport-security", "alt-svc"] {
        assert!(reply.headers.get(dropped).is_none(), "{dropped}");
    }
}

#[tokio::test]
async fn the_path_reaches_the_project_as_the_browser_sent_it() {
    let (app, _) = previewing(State::Ready, ME).await;
    let reply = app
        .send(raw(
            Method::GET,
            "/api/v1/workbench/sessions/s1/preview/a%3Fb%23c",
            &[("authorization", BEARER)],
            "",
        ))
        .await;
    assert_eq!(reply.text(), "/a%3Fb%23c");
}

#[tokio::test]
async fn an_expired_token_is_401() {
    let (app, _) = previewing(State::Ready, ME).await;
    let secret = SecretBox::new(&[7u8; 32]).unwrap();
    let token =
        crate::preview::seal(&secret, "s1", ME, chrono::Duration::seconds(-1), Utc::now()).unwrap();
    let reply = app
        .send(raw(
            Method::GET,
            &format!("/api/v1/workbench/sessions/s1/preview/~{token}/"),
            &[],
            "",
        ))
        .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        reply.error(),
        "invalid token: the preview token has expired"
    );
}

#[tokio::test]
async fn the_project_cannot_weaken_the_sandbox() {
    let (app, _) = previewing(State::Ready, ME).await;
    let reply = app
        .send(raw(
            Method::GET,
            "/api/v1/workbench/sessions/s1/preview/csp",
            &[("authorization", BEARER)],
            "",
        ))
        .await;
    let policies: Vec<&str> = reply
        .headers
        .get_all("content-security-policy")
        .iter()
        .map(|value| value.to_str().unwrap())
        .collect();
    assert!(
        policies.contains(&"sandbox allow-scripts allow-forms"),
        "{policies:?}"
    );
    assert_eq!(reply.headers["referrer-policy"], "no-referrer");
}

#[rstest]
#[case("/api/v1/workbench/sessions/s1/preview/~garbage/")]
#[case("/api/v1/workbench/sessions/s1/preview/~/")]
#[case("/api/v1/workbench/sessions/s1/preview/~")]
#[tokio::test]
async fn a_bad_token_in_the_path_is_401(#[case] uri: &str) {
    let (app, _) = previewing(State::Ready, ME).await;
    let reply = app.send(raw(Method::GET, uri, &[], "")).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        reply.error(),
        "invalid token: the preview token was not sealed by this server: envelope too short"
    );
}

#[tokio::test]
async fn a_token_of_another_session_is_401() {
    let (app, _) = previewing(State::Ready, ME).await;
    let url = access_url(&app)
        .await
        .replace("/sessions/s1/", "/sessions/s2/");
    let reply = app.send(raw(Method::GET, &url, &[], "")).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        reply.error(),
        "invalid token: the preview token is for another session"
    );
}

#[tokio::test]
async fn a_cookie_no_longer_grants_the_preview() {
    let (app, _) = previewing(State::Ready, ME).await;
    let token = access_url(&app)
        .await
        .split('~')
        .nth(1)
        .unwrap()
        .trim_end_matches('/')
        .to_owned();
    let reply = app
        .send(raw(
            Method::GET,
            "/api/v1/workbench/sessions/s1/preview/",
            &[("cookie", &format!("fb_preview={token}"))],
            "",
        ))
        .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_token_whose_session_is_no_longer_ready_is_404() {
    let (app, fake) = previewing(State::Ready, ME).await;
    let url = access_url(&app).await;
    *fake.sessions.lock().unwrap() = vec![session(State::Stopped)];
    let reply = app.send(raw(Method::GET, &url, &[], "")).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[rstest]
#[case::not_ready(State::Installing, ME)]
#[case::stopped(State::Stopped, ME)]
#[case::on_another_workbench(State::Ready, "bob")]
#[tokio::test]
async fn the_preview_is_404_unless_the_session_is_ready_on_the_callers_workbench(
    #[case] state: State,
    #[case] holder: &str,
) {
    let (app, _) = previewing(state, holder).await;
    let reply = app
        .send(raw(
            Method::GET,
            "/api/v1/workbench/sessions/s1/preview/",
            &[("authorization", BEARER)],
            "",
        ))
        .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn an_unknown_session_is_404() {
    let (app, _) = previewing(State::Ready, ME).await;
    let reply = app
        .send(raw(
            Method::GET,
            "/api/v1/workbench/sessions/nope/preview/",
            &[("authorization", BEARER)],
            "",
        ))
        .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_project_that_does_not_answer_is_502() {
    let (app, fake) = previewing(State::Ready, ME).await;
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    *fake.address.lock().unwrap() = Some(closed.local_addr().unwrap());
    drop(closed);
    let reply = app
        .send(raw(
            Method::GET,
            "/api/v1/workbench/sessions/s1/preview/",
            &[("authorization", BEARER)],
            "",
        ))
        .await;
    assert_eq!(reply.status, StatusCode::BAD_GATEWAY);
    assert!(
        reply
            .error()
            .starts_with("the project did not answer: error sending request"),
        "{}",
        reply.error()
    );
}

#[tokio::test]
async fn a_project_without_an_address_is_502_and_says_why() {
    let (app, fake) = previewing(State::Ready, ME).await;
    *fake.address.lock().unwrap() = None;
    let reply = app
        .send(raw(
            Method::GET,
            "/api/v1/workbench/sessions/s1/preview/",
            &[("authorization", BEARER)],
            "",
        ))
        .await;
    assert_eq!(reply.status, StatusCode::BAD_GATEWAY);
    assert_eq!(reply.error(), "the project is not reachable: no address");
}

#[tokio::test]
async fn a_preview_whose_unit_cannot_be_read_is_500_and_says_why() {
    let (app, _) = previewing(State::Ready, ME).await;
    app.work
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let reply = app
        .send(raw(
            Method::GET,
            "/api/v1/workbench/sessions/s1/preview/",
            &[("authorization", BEARER)],
            "",
        ))
        .await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        reply.error(),
        "failed to get the unit of work: fake work store: database is down"
    );
}

mod terminal {
    use std::time::Duration;

    use fb_engine::terminals::{Command, Output};
    use fb_workbench::TerminalSize;
    use futures::{SinkExt, StreamExt};
    use tokio::net::TcpListener;
    use tokio::time::timeout;
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

    use super::*;

    const WAIT: Duration = Duration::from_secs(5);

    type Socket = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;

    async fn connect(app: &TestApp, id: &str) -> Socket {
        connect_to(app, id, "t1").await
    }

    async fn connect_to(app: &TestApp, id: &str, terminal: &str) -> Socket {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router = app.router.clone();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        let url = format!("ws://{addr}/api/v1/workbench/sessions/{id}/terminals/{terminal}");
        tokio_tungstenite::connect_async(url).await.unwrap().0
    }

    async fn auth(socket: &mut Socket) {
        socket
            .send(Message::text(
                json!({"type": "auth", "payload": {"token": "anything"}}).to_string(),
            ))
            .await
            .unwrap();
    }

    async fn next(socket: &mut Socket) -> Message {
        loop {
            match timeout(WAIT, socket.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap()
            {
                Message::Ping(_) | Message::Pong(_) => {}
                other => return other,
            }
        }
    }

    async fn expect_close(socket: &mut Socket, code: u16) {
        loop {
            match timeout(WAIT, socket.next()).await.unwrap() {
                Some(Ok(Message::Close(Some(frame)))) => {
                    assert_eq!(frame.code, CloseCode::from(code));
                    return;
                }
                Some(Ok(Message::Text(text))) => panic!("unexpected text {text}"),
                Some(Ok(_)) => {}
                other => panic!("expected close {code}, got {other:?}"),
            }
        }
    }

    async fn close_frame(socket: &mut Socket) -> (u16, String) {
        loop {
            match timeout(WAIT, socket.next()).await.unwrap() {
                Some(Ok(Message::Close(Some(frame)))) => {
                    return (u16::from(frame.code), frame.reason.as_str().to_owned());
                }
                Some(Ok(Message::Text(text))) => panic!("unexpected text {text}"),
                Some(Ok(_)) => {}
                other => panic!("expected a close frame, got {other:?}"),
            }
        }
    }

    fn ready_app() -> (TestApp, Arc<FakeWorkbench>) {
        let fake = FakeWorkbench::with(session(State::Ready));
        fake.terminals
            .lock()
            .unwrap()
            .push(fb_engine::terminals::Info {
                id: "t1".into(),
                kind: Kind::Agent(Agent::Copilot),
                activity: Activity::Waiting,
                command: String::new(),
            });
        let app = app_with(vec![unit("u1", Place::Workbench, ME)], Some(fake.clone()));
        (app, fake)
    }

    #[tokio::test]
    async fn an_unknown_terminal_closes_with_4004() {
        let (app, _) = ready_app();
        let mut socket = connect_to(&app, "s1", "nope").await;
        auth(&mut socket).await;
        expect_close(&mut socket, 4004).await;
    }

    #[tokio::test]
    async fn the_terminal_replays_then_streams_output_as_binary_frames() {
        let (app, fake) = ready_app();
        *fake.replay.lock().unwrap() = b"earlier".to_vec();
        let mut socket = connect(&app, "s1").await;

        auth(&mut socket).await;

        assert_eq!(
            next(&mut socket).await,
            Message::text(r#"{"type":"auth_ok"}"#)
        );
        assert_eq!(
            next(&mut socket).await,
            Message::binary(b"earlier".to_vec())
        );
        fake.output.send(Output::Data(b"hello".to_vec())).unwrap();
        assert_eq!(next(&mut socket).await, Message::binary(b"hello".to_vec()));
    }

    #[tokio::test]
    async fn without_a_replay_no_empty_frame_is_sent() {
        let (app, fake) = ready_app();
        let mut socket = connect(&app, "s1").await;
        auth(&mut socket).await;
        next(&mut socket).await;
        fake.output.send(Output::Data(b"x".to_vec())).unwrap();
        assert_eq!(next(&mut socket).await, Message::binary(b"x".to_vec()));
    }

    #[tokio::test]
    async fn input_and_resize_reach_the_terminal() {
        let (app, fake) = ready_app();
        let mut socket = connect(&app, "s1").await;
        auth(&mut socket).await;
        next(&mut socket).await;

        socket
            .send(Message::binary(b"ls\n".to_vec()))
            .await
            .unwrap();
        socket
            .send(Message::text(
                json!({"type": "resize", "payload": {"cols": 120, "rows": 40}}).to_string(),
            ))
            .await
            .unwrap();
        for bad in [
            json!({"type": "resize", "payload": {"cols": 0, "rows": 40}}),
            json!({"type": "resize", "payload": {"cols": 1001, "rows": 40}}),
            json!({"type": "resize", "payload": {"cols": "x"}}),
            json!({"type": "unknown"}),
        ] {
            socket.send(Message::text(bad.to_string())).await.unwrap();
        }
        socket.send(Message::text("not json")).await.unwrap();
        socket.send(Message::binary(b"end".to_vec())).await.unwrap();

        let mut commands = fake.commands.lock().unwrap().take().unwrap();
        let mut got = Vec::new();
        for _ in 0..3 {
            got.push(timeout(WAIT, commands.recv()).await.unwrap().unwrap());
        }
        assert!(matches!(&got[0], Command::Input(bytes) if bytes == b"ls\n"));
        assert!(matches!(
            &got[1],
            Command::Resize(size) if *size == TerminalSize { cols: 120, rows: 40 }
        ));
        assert!(matches!(&got[2], Command::Input(bytes) if bytes == b"end"));
    }

    #[tokio::test]
    async fn when_the_agent_exits_the_client_is_told_and_the_socket_closes() {
        let (app, fake) = ready_app();
        let mut socket = connect(&app, "s1").await;
        auth(&mut socket).await;
        next(&mut socket).await;

        fake.output.send(Output::Exit(7)).unwrap();

        assert_eq!(
            next(&mut socket).await,
            Message::text(r#"{"type":"exit","payload":{"code":7}}"#)
        );
        expect_close(&mut socket, 1000).await;
    }

    #[tokio::test]
    async fn a_failed_handshake_closes_with_4001() {
        let (app, _) = ready_app();
        let mut socket = connect(&app, "s1").await;
        socket.send(Message::text("{}")).await.unwrap();
        expect_close(&mut socket, 4001).await;
    }

    #[tokio::test]
    async fn an_empty_token_closes_with_4001() {
        let (app, _) = ready_app();
        let mut socket = connect(&app, "s1").await;
        socket
            .send(Message::text(
                json!({"type": "auth", "payload": {"token": ""}}).to_string(),
            ))
            .await
            .unwrap();
        expect_close(&mut socket, 4001).await;
    }

    #[rstest]
    #[case::never_signed_in("Bearer-nobody-signed-in-with")]
    #[case::a_task_token("fbtask_x")]
    #[tokio::test]
    async fn a_token_that_is_not_a_person_closes_with_4001(#[case] token: &str) {
        let (app, _) = ready_app();
        let mut socket = connect(&app, "s1").await;
        socket
            .send(Message::text(
                json!({"type": "auth", "payload": {"token": token}}).to_string(),
            ))
            .await
            .unwrap();
        expect_close(&mut socket, 4001).await;
    }

    #[rstest]
    #[case::unknown_session("nope", State::Ready, ME)]
    #[case::not_ready("s1", State::Installing, ME)]
    #[case::stopped("s1", State::Stopped, ME)]
    #[case::another_workbench("s1", State::Ready, "bob")]
    #[tokio::test]
    async fn an_unavailable_terminal_closes_with_4004_and_never_says_auth_ok(
        #[case] id: &str,
        #[case] state: State,
        #[case] holder: &str,
    ) {
        let fake = FakeWorkbench::with(session(state));
        let app = app_with(vec![unit("u1", Place::Workbench, holder)], Some(fake));
        let mut socket = connect(&app, id).await;
        auth(&mut socket).await;
        expect_close(&mut socket, 4004).await;
    }

    #[rstest]
    #[case::not_an_auth("{}", "the first message must be of type auth, not \"\"")]
    #[case::empty_token(r#"{"type":"auth","payload":{"token":""}}"#, "the auth token is empty")]
    #[case::not_json(
        "nope",
        "the first message is not a JSON envelope: expected ident at line 1 column 2"
    )]
    #[tokio::test]
    async fn a_failed_handshake_says_why_in_the_close_frame(
        #[case] first: &str,
        #[case] reason: &str,
    ) {
        let (app, _) = ready_app();
        let mut socket = connect(&app, "s1").await;
        socket.send(Message::text(first)).await.unwrap();
        assert_eq!(
            close_frame(&mut socket).await,
            (CLOSE_AUTH, reason.to_owned())
        );
    }

    const CLOSE_AUTH: u16 = 4001;

    #[rstest]
    #[case::unknown_session("nope", false, 4004, "no ready session nope on your workbench")]
    #[case::store_down(
        "s1",
        true,
        1011,
        "failed to get the unit of work: fake work store: database is down"
    )]
    #[tokio::test]
    async fn a_terminal_that_cannot_open_says_why_in_the_close_frame(
        #[case] id: &str,
        #[case] store_down: bool,
        #[case] code: u16,
        #[case] reason: &str,
    ) {
        let (app, _) = ready_app();
        app.work
            .fail
            .store(store_down, std::sync::atomic::Ordering::SeqCst);
        let mut socket = connect(&app, id).await;
        auth(&mut socket).await;
        assert_eq!(close_frame(&mut socket).await, (code, reason.to_owned()));
    }

    #[tokio::test]
    async fn without_the_workbench_the_terminal_closes_with_4004() {
        let app = app_with(vec![unit("u1", Place::Workbench, ME)], None);
        let mut socket = connect(&app, "s1").await;
        auth(&mut socket).await;
        expect_close(&mut socket, 4004).await;
    }
}
