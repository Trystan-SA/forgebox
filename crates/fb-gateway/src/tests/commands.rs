use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::http::{Method, StatusCode};
use chrono::Utc;
use fb_engine::terminals::{AttachError, Offered};
use fb_storage::workbench::Session;
use fb_storage::{Place, Project, ProjectCommand, Unit};
use fb_workbench::{Agent, Command, Kind, State};
use rstest::rstest;
use serde_json::{Value, json};

use super::fakes::{FakeWorkbench, Options, Reply, TestApp};

const ME: &str = "authenticated-user";
const COMMANDS: &str = "/api/v1/projects/p1/commands";
const RUN: &str = "/api/v1/units/u1/session/commands/c1/run";

async fn call(app: &TestApp, method: Method, path: &str, body: Option<Value>) -> Reply {
    let body = body.map(|b| b.to_string());
    app.request(method, path, Some("Bearer anything"), body.as_deref())
        .await
}

fn project(id: &str) -> Project {
    let now = Utc::now();
    Project {
        id: id.to_owned(),
        name: format!("project {id}"),
        repository: format!("https://git.example.com/acme/{id}.git"),
        created_by: ME.to_owned(),
        created_at: now,
        updated_at: now,
    }
}

fn saved(id: &str, project_id: &str, name: &str, kind: &str, text: &str) -> ProjectCommand {
    let now = Utc::now();
    ProjectCommand {
        id: id.to_owned(),
        project_id: project_id.to_owned(),
        command: Command::parse(name, kind, text).unwrap(),
        created_by: "ana".to_owned(),
        created_at: now,
        updated_at: now,
    }
}

fn unit(holder: &str) -> Unit {
    let now = Utc::now();
    Unit {
        id: "u1".to_owned(),
        project_id: "p1".to_owned(),
        title: "Worker 1".to_owned(),
        request: String::new(),
        branch: String::new(),
        place: Place::Workbench,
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

pub(super) fn app_of(
    workbench: Option<Arc<FakeWorkbench>>,
    commands: Vec<ProjectCommand>,
) -> TestApp {
    let app = TestApp::with(Options {
        workbench: workbench.map(|w| w as Arc<dyn crate::ports::WorkbenchApi>),
        ..Options::default()
    });
    {
        let mut work = app.work.lock();
        work.projects = vec![project("p1"), project("p2")];
        work.units = vec![unit(ME)];
        work.commands = commands;
    }
    app
}

pub(super) fn worker(state: State) -> Arc<FakeWorkbench> {
    let mut session = Session::starting("s1", "u1", Agent::Copilot, ME, Utc::now());
    session.state = state;
    session.step = state.step();
    session.sandbox_id = "box-1".into();
    FakeWorkbench::with(session)
}

#[rstest]
#[case(json!({"kind": "shell", "text": " npm run dev "}), "npm run dev", "shell", "npm run dev")]
#[case(json!({"kind": "shell", "text": "make dev", "name": null}), "make dev", "shell", "make dev")]
#[case(json!({"kind": "claude", "text": "Start the API", "name": "API"}), "API", "claude", "Start the API")]
#[tokio::test]
async fn an_added_command_is_answered_and_listed(
    #[case] body: Value,
    #[case] name: &str,
    #[case] kind: &str,
    #[case] text: &str,
) {
    let app = app_of(None, vec![saved("c2", "p2", "", "shell", "elsewhere")]);

    let reply = call(&app, Method::POST, COMMANDS, Some(body)).await;

    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    let added = reply.json();
    assert_eq!(added["name"], name);
    assert_eq!(added["kind"], kind);
    assert_eq!(added["text"], text);
    assert_eq!(added["project_id"], "p1");
    assert_eq!(added["created_by"], ME);
    let listed = call(&app, Method::GET, COMMANDS, None).await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.json(), json!([added]));
}

#[tokio::test]
async fn a_project_without_a_command_lists_none() {
    let reply = call(&app_of(None, vec![]), Method::GET, COMMANDS, None).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json(), json!([]));
}

#[rstest]
#[case(json!({"kind": "codex", "text": "x"}), "kind must be one of shell, copilot, claude")]
#[case(json!({"text": "x"}), "kind must be one of shell, copilot, claude")]
#[case(json!({"kind": "shell"}), "text is required")]
#[case(json!({"kind": "shell", "text": "a\u{0}b"}), "text holds a control character")]
#[case(json!({"kind": "shell", "text": "a".repeat(1001)}), "text is longer than 1000 characters")]
#[case(json!({"kind": "shell", "text": "x", "name": "a\nb"}), "name must be one line of at most 60 characters")]
#[tokio::test]
async fn what_breaks_a_rule_is_refused_with_the_rule(#[case] body: Value, #[case] message: &str) {
    let app = app_of(None, vec![saved("c1", "p1", "", "shell", "make dev")]);
    let revising = format!("{COMMANDS}/c1");
    for (method, path) in [(Method::POST, COMMANDS), (Method::PUT, revising.as_str())] {
        let reply = call(&app, method, path, Some(body.clone())).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        assert_eq!(reply.error(), message);
    }
    let work = app.work.lock();
    assert_eq!(work.commands.len(), 1);
    assert_eq!(work.commands[0].command.text(), "make dev");
}

#[tokio::test]
async fn a_body_that_is_not_json_is_refused() {
    let app = app_of(None, vec![]);
    let reply = app
        .request(Method::POST, COMMANDS, Some("Bearer anything"), Some("{"))
        .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_name_already_used_in_the_project_is_refused() {
    let app = app_of(
        None,
        vec![
            saved("c1", "p1", "Start", "shell", "make dev"),
            saved("c2", "p1", "Test", "shell", "make test"),
        ],
    );
    let body = json!({"kind": "shell", "text": "npm start", "name": "Start"});
    let revising = format!("{COMMANDS}/c2");
    for (method, path) in [(Method::POST, COMMANDS), (Method::PUT, revising.as_str())] {
        let reply = call(&app, method, path, Some(body.clone())).await;
        assert_eq!(reply.status, StatusCode::CONFLICT);
        assert_eq!(reply.error(), "a command with this name already exists");
    }
}

#[tokio::test]
async fn a_revision_replaces_the_three_fields() {
    let app = app_of(None, vec![saved("c1", "p1", "Start", "shell", "make dev")]);
    let reply = call(
        &app,
        Method::PUT,
        &format!("{COMMANDS}/c1"),
        Some(json!({"kind": "claude", "text": "Start it"})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    let revised = reply.json();
    assert_eq!(
        (
            &revised["id"],
            &revised["name"],
            &revised["kind"],
            &revised["text"]
        ),
        (
            &json!("c1"),
            &json!("Start it"),
            &json!("claude"),
            &json!("Start it")
        )
    );
}

#[tokio::test]
async fn a_removed_command_is_gone() {
    let app = app_of(None, vec![saved("c1", "p1", "", "shell", "make dev")]);
    let path = format!("{COMMANDS}/c1");
    let reply = call(&app, Method::DELETE, &path, None).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json(), json!({"status": "deleted"}));
    let again = call(&app, Method::DELETE, &path, None).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
    assert_eq!(again.error(), "command not found");
}

#[rstest]
#[case(Method::PUT)]
#[case(Method::DELETE)]
#[tokio::test]
async fn a_command_of_another_project_is_not_found(#[case] method: Method) {
    let app = app_of(None, vec![saved("c1", "p2", "", "shell", "make dev")]);
    let body = json!({"kind": "shell", "text": "x"});
    let reply = call(&app, method, &format!("{COMMANDS}/c1"), Some(body)).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.error(), "command not found");
    assert_eq!(app.work.lock().commands.len(), 1);
}

#[rstest]
#[case(Method::GET, "")]
#[case(Method::POST, "")]
#[case(Method::PUT, "/c1")]
#[case(Method::DELETE, "/c1")]
#[tokio::test]
async fn an_unknown_project_is_not_found(#[case] method: Method, #[case] rest: &str) {
    let app = app_of(None, vec![]);
    let body = json!({"kind": "shell", "text": "x"});
    let path = format!("/api/v1/projects/nope/commands{rest}");
    let reply = call(&app, method, &path, Some(body)).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.error(), "project not found");
}

#[tokio::test]
async fn a_store_that_fails_answers_500() {
    let app = app_of(None, vec![]);
    app.work.fail.store(true, Ordering::SeqCst);
    let reply = call(&app, Method::GET, COMMANDS, None).await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[rstest]
#[case(None, StatusCode::UNAUTHORIZED, "sign in again")]
#[case(Some("Bearer "), StatusCode::UNAUTHORIZED, "sign in again")]
#[case(
    Some("Bearer never-signed-in"),
    StatusCode::UNAUTHORIZED,
    "sign in again"
)]
#[case(
    Some("Bearer fbtask_x"),
    StatusCode::FORBIDDEN,
    "only a signed-in person can do this"
)]
#[tokio::test]
async fn only_a_signed_in_person_reaches_the_commands(
    #[case] auth: Option<&str>,
    #[case] status: StatusCode,
    #[case] message: &str,
) {
    let fake = worker(State::Ready);
    let app = app_of(
        Some(fake.clone()),
        vec![saved("c1", "p1", "", "shell", "make dev")],
    );
    let body = r#"{"kind":"shell","text":"x"}"#;
    let one = format!("{COMMANDS}/c1");
    for (method, path) in [
        (Method::GET, COMMANDS),
        (Method::POST, COMMANDS),
        (Method::PUT, one.as_str()),
        (Method::DELETE, one.as_str()),
        (Method::POST, RUN),
    ] {
        let reply = app.request(method.clone(), path, auth, Some(body)).await;
        assert_eq!(reply.status, status, "{method} {path}");
        assert_eq!(reply.error(), message, "{method} {path}");
    }
    assert_eq!(app.work.lock().commands.len(), 1);
    assert!(fake.ran.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_person_with_no_right_to_manage_adds_and_runs_a_command() {
    let app = app_of(
        Some(worker(State::Ready)),
        vec![saved("c1", "p1", "", "shell", "make dev")],
    );
    app.accounts.allow("plain", fb_auth::Role::User);
    let body = r#"{"kind":"shell","text":"npm run dev"}"#;
    for (path, body) in [(COMMANDS, Some(body)), (RUN, None)] {
        let reply = app
            .request(Method::POST, path, Some("Bearer plain"), body)
            .await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    }
}

#[tokio::test]
async fn running_a_command_answers_201_with_its_terminal() {
    let fake = worker(State::Ready);
    let command = saved("c1", "p1", "Start", "shell", "make dev");
    let app = app_of(Some(fake.clone()), vec![command.clone()]);

    let reply = call(&app, Method::POST, RUN, None).await;

    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    assert_eq!(
        reply.json(),
        json!({"id": "t-run", "kind": "shell", "activity": "waiting", "command": "Start"})
    );
    assert_eq!(*fake.ran.lock().unwrap(), vec![command.command]);
}

#[rstest]
#[case(State::Starting)]
#[case(State::Installing)]
#[case(State::Failed)]
#[case(State::Stopped)]
#[tokio::test]
async fn a_command_runs_only_in_a_ready_session(#[case] state: State) {
    let fake = worker(state);
    let app = app_of(
        Some(fake.clone()),
        vec![saved("c1", "p1", "", "shell", "make dev")],
    );
    let reply = call(&app, Method::POST, RUN, None).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.error(), "the session is not ready");
    assert!(fake.ran.lock().unwrap().is_empty());
}

#[rstest]
#[case(vec![])]
#[case(vec![saved("c1", "p2", "", "shell", "make dev")])]
#[tokio::test]
async fn a_command_that_the_project_of_the_unit_lacks_is_not_run(
    #[case] commands: Vec<ProjectCommand>,
) {
    let fake = worker(State::Ready);
    let app = app_of(Some(fake.clone()), commands);
    let reply = call(&app, Method::POST, RUN, None).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.error(), "command not found");
    assert!(fake.ran.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_command_is_not_run_in_the_worker_of_someone_else() {
    let fake = worker(State::Ready);
    let app = app_of(
        Some(fake.clone()),
        vec![saved("c1", "p1", "", "shell", "make dev")],
    );
    app.work.lock().units = vec![unit("ana")];
    let reply = call(&app, Method::POST, RUN, None).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.error(), "unit of work not found");
    assert!(fake.ran.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_kind_that_the_worker_does_not_offer_is_refused() {
    let fake = worker(State::Ready);
    *fake.offered.lock().unwrap() = vec![Offered {
        kind: Kind::Shell,
        connected: true,
    }];
    let app = app_of(
        Some(fake.clone()),
        vec![saved("c1", "p1", "", "claude", "Start it")],
    );
    let reply = call(&app, Method::POST, RUN, None).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.error(), "this worker does not offer claude");
    assert!(fake.ran.lock().unwrap().is_empty());
}

#[rstest]
#[case(
    AttachError::NotAvailable,
    StatusCode::CONFLICT,
    "the session is not ready"
)]
#[case(
    AttachError::NoConnection,
    StatusCode::CONFLICT,
    "no GitHub connection for copilot: connect GitHub in Settings, under GitHub"
)]
#[case(
    AttachError::Backend(fb_workbench::Error::Backend("no pty".into())),
    StatusCode::INTERNAL_SERVER_ERROR,
    "failed to run the command"
)]
#[tokio::test]
async fn a_command_that_cannot_run_says_why(
    #[case] failure: AttachError,
    #[case] status: StatusCode,
    #[case] message: &str,
) {
    let fake = worker(State::Ready);
    *fake.open_error.lock().unwrap() = Some(failure);
    let app = app_of(
        Some(fake),
        vec![saved("c1", "p1", "", "copilot", "Start it")],
    );
    let reply = call(&app, Method::POST, RUN, None).await;
    assert_eq!(reply.status, status);
    assert!(reply.error().contains(message), "{}", reply.error());
}

#[tokio::test]
async fn without_a_workbench_commands_are_kept_but_not_run() {
    let app = app_of(None, vec![saved("c1", "p1", "", "shell", "make dev")]);
    let listed = call(&app, Method::GET, COMMANDS, None).await;
    assert_eq!(listed.status, StatusCode::OK);
    let reply = call(&app, Method::POST, RUN, None).await;
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
}

const SIGN_IN: &str = "/api/v1/workbench/claude/sign-in";

#[rstest]
#[case(true)]
#[case(false)]
#[tokio::test]
async fn a_person_reads_whether_they_are_signed_in_to_claude(#[case] held: bool) {
    let fake = worker(State::Ready);
    *fake.claude.lock().unwrap() = Some(held);
    let app = app_of(Some(fake), Vec::new());
    let reply = call(&app, Method::GET, SIGN_IN, None).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json(), serde_json::json!({ "signed_in": held }));
}

#[tokio::test]
async fn a_sign_in_that_cannot_be_read_is_an_error() {
    let app = app_of(Some(worker(State::Ready)), Vec::new());
    let reply = call(&app, Method::GET, SIGN_IN, None).await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn without_a_workbench_there_is_no_sign_in_to_read() {
    let app = app_of(None, Vec::new());
    let reply = call(&app, Method::GET, SIGN_IN, None).await;
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn an_anonymous_caller_reads_no_sign_in() {
    let app = app_of(Some(worker(State::Ready)), Vec::new());
    let reply = app.get(SIGN_IN).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}
