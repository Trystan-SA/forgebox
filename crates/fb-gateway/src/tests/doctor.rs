use std::sync::Arc;

use async_trait::async_trait;
use axum::http::{Method, StatusCode};
use chrono::Utc;
use fb_auth::Role;
use fb_sdk::{
    CompletionRequest, CompletionResponse, Model, Plugin, ProviderPlugin, StreamResponse,
};
use fb_storage::{Place, RunStatus, Unit, UnitRun};
use rstest::rstest;
use serde_json::{Map, Value, json};

use super::fakes::{FakeWorkbench, Options, Reply, TestApp};

const BEARER: &str = "Bearer anything";

struct Fake;

#[async_trait]
impl Plugin for Fake {
    fn name(&self) -> &str {
        "OpenAI"
    }
    fn version(&self) -> &str {
        "1"
    }
    async fn init(&self, _: Map<String, Value>) -> fb_sdk::Result<()> {
        Ok(())
    }
    async fn shutdown(&self) -> fb_sdk::Result<()> {
        Ok(())
    }
}

#[async_trait]
impl ProviderPlugin for Fake {
    fn models(&self) -> Vec<Model> {
        vec![Model {
            id: "gpt-4.1".into(),
            name: "GPT-4.1".into(),
            ..Model::default()
        }]
    }
    async fn stream(&self, _: &CompletionRequest) -> fb_sdk::Result<StreamResponse> {
        Err(fb_sdk::Error::other("not used"))
    }
    async fn complete(&self, _: &CompletionRequest) -> fb_sdk::Result<CompletionResponse> {
        Err(fb_sdk::Error::other("not used"))
    }
}

fn unit(id: &str, holder: &str) -> Unit {
    let now = Utc::now();
    Unit {
        id: id.into(),
        project_id: "p1".into(),
        title: "T".into(),
        request: "R".into(),
        branch: String::new(),
        place: Place::Workbench,
        holder: holder.into(),
        factory_id: String::new(),
        line_id: String::new(),
        node_id: String::new(),
        state: None,
        reason: String::new(),
        created_by: holder.into(),
        created_at: now,
        updated_at: now,
    }
}

fn run(unit_id: &str, status: RunStatus) -> UnitRun {
    UnitRun {
        id: format!("run-{unit_id}"),
        unit_id: unit_id.into(),
        factory_id: "f1".into(),
        line_id: "a1".into(),
        line_name: "Coder".into(),
        exit_id: String::new(),
        model: String::new(),
        status,
        paused: false,
        activity: String::new(),
        sandbox_id: String::new(),
        given: fb_storage::Given::default(),
        meter: fb_workbench::Meter::default(),
        error: String::new(),
        started_at: Utc::now(),
        ended_at: None,
    }
}

fn app(claude: Option<bool>) -> TestApp {
    let workbench = claude.map(|connected| {
        let fake = FakeWorkbench::default();
        *fake.claude.lock().unwrap() = Some(connected);
        Arc::new(fake) as Arc<dyn crate::ports::WorkbenchApi>
    });
    let app = TestApp::with(Options {
        workbench,
        ..Options::default()
    });
    app.registry.register_provider(Arc::new(Fake));
    app.accounts.allow("anything", Role::User);
    {
        let mut work = app.work.lock();
        work.units.push(unit("u1", "authenticated-user"));
        work.units.push(unit("fresh", "authenticated-user"));
        work.units.push(unit("hidden", "someone-else"));
        work.runs.push(run("u1", RunStatus::Failed));
        work.runs.push(run("fresh", RunStatus::Running));
        work.runs.push(run("hidden", RunStatus::Failed));
    }
    app
}

async fn call(app: &TestApp, method: Method, path: &str, body: Option<Value>) -> Reply {
    let body = body.map(|b| b.to_string());
    app.request(method, path, Some(BEARER), body.as_deref())
        .await
}

async fn ask(app: &TestApp, unit: &str, body: Value) -> Reply {
    call(
        app,
        Method::POST,
        &format!("/api/v1/units/{unit}/diagnoses"),
        Some(body),
    )
    .await
}

#[rstest]
#[case::no_workbench(None, false)]
#[case::not_connected(Some(false), false)]
#[case::connected(Some(true), true)]
#[tokio::test]
async fn claude_is_offered_to_a_connected_person_beside_the_configured_providers(
    #[case] claude: Option<bool>,
    #[case] offered: bool,
) {
    let app = app(claude);

    let reply = call(&app, Method::GET, "/api/v1/doctor/providers", None).await;

    assert_eq!(reply.status, StatusCode::OK);
    let choices = reply.json();
    let choices = choices.as_array().unwrap();
    assert_eq!(choices.len(), if offered { 2 } else { 1 });
    let openai = choices.last().unwrap();
    assert_eq!(
        *openai,
        json!({"id":"OpenAI","label":"OpenAI","models":[{"id":"gpt-4.1","label":"GPT-4.1"}]})
    );
    if offered {
        assert_eq!(choices[0]["id"], "claude");
        assert_eq!(choices[0]["models"][0], json!({"id":"","label":"Default"}));
        assert!(choices[0]["models"].as_array().unwrap().len() > 1);
    }
}

#[rstest]
#[case::configured(json!({"provider":"OpenAI","model":"gpt-4.1"}), "OpenAI", "gpt-4.1")]
#[case::claude_default(json!({"provider":"claude"}), "claude", "")]
#[case::claude_model(json!({"provider":"claude","model":"claude-haiku-5-5"}), "claude", "claude-haiku-5-5")]
#[tokio::test]
async fn a_diagnosis_is_asked_for_and_listed(
    #[case] body: Value,
    #[case] provider: &str,
    #[case] model: &str,
) {
    let app = app(Some(true));

    let reply = ask(&app, "u1", body).await;

    assert_eq!(reply.status, StatusCode::ACCEPTED);
    let asked = reply.json();
    assert_eq!(asked["provider"], provider);
    assert_eq!(asked["model"], model);
    assert_eq!(asked["status"], "running");
    assert_eq!(asked["requested_by"], "authenticated-user");
    assert_eq!(asked["cost_usd"], Value::Null);
    assert_eq!(asked["input_tokens"], 0);
    let listed = call(&app, Method::GET, "/api/v1/units/u1/diagnoses", None).await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.json()[0]["id"], asked["id"]);
}

#[rstest]
#[case("u1", json!({}), 400, "provider is required")]
#[case("u1", json!({"provider":"Gone","model":"m"}), 400, "provider \"Gone\" is not available")]
#[case("u1", json!({"provider":"OpenAI"}), 400, "model is required")]
#[case("u1", json!({"provider":"OpenAI","model":"o9"}), 400, "model \"o9\" is not offered by OpenAI")]
#[case("u1", json!({"provider":"claude","model":"o9"}), 400, "model \"o9\" is not offered by claude")]
#[case("fresh", json!({"provider":"claude"}), 409, "no run has ended yet")]
#[case("hidden", json!({"provider":"claude"}), 404, "unit of work not found")]
#[case("nothing", json!({"provider":"claude"}), 404, "unit of work not found")]
#[tokio::test]
async fn a_diagnosis_is_refused_with_its_reason(
    #[case] unit: &str,
    #[case] body: Value,
    #[case] status: u16,
    #[case] why: &str,
) {
    let app = app(Some(true));

    let reply = ask(&app, unit, body).await;

    assert_eq!(reply.status.as_u16(), status);
    assert_eq!(reply.json()["error"], why);
}

#[tokio::test]
async fn claude_cannot_be_chosen_by_a_person_who_is_not_connected() {
    let app = app(Some(false));

    let reply = ask(&app, "u1", json!({"provider":"claude"})).await;

    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        reply.json()["error"],
        "provider \"claude\" is not available"
    );
}

#[tokio::test]
async fn a_unit_has_one_running_diagnosis_at_a_time() {
    let app = app(Some(true));
    ask(&app, "u1", json!({"provider":"claude"})).await;

    let reply = ask(&app, "u1", json!({"provider":"claude"})).await;

    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.json()["error"], "a diagnosis is already running");
}

#[rstest]
#[case(Method::GET, "/api/v1/doctor/providers")]
#[case(Method::POST, "/api/v1/units/u1/diagnoses")]
#[tokio::test]
async fn only_a_signed_in_person_asks(#[case] method: Method, #[case] path: &str) {
    let app = app(Some(true));

    let reply = app.request(method, path, None, Some("{}")).await;

    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_diagnoses_of_a_unit_one_cannot_see_are_not_found() {
    let app = app(None);

    let reply = call(&app, Method::GET, "/api/v1/units/hidden/diagnoses", None).await;

    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}
