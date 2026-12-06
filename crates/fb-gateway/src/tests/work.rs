use std::sync::atomic::Ordering;

use axum::http::{Method, StatusCode};
use chrono::Utc;
use fb_sdk::AutomationRecord;
use fb_storage::{Factory, Line, Place, Project, Unit, UnitState};
use rstest::rstest;
use serde_json::{Value, json};

use super::fakes::{Reply, TestApp};

const ME: &str = "authenticated-user";
const BEARER: &str = "Bearer anything";
const PROJECT: &str = "p1";
const OTHER_PROJECT: &str = "p2";
const FACTORY: &str = "f1";
const LINE: &str = "a1";
const REFUSED: &str = "repository must be an https://, ssh:// or user@host:path address";

async fn call(app: &TestApp, method: Method, path: &str, body: Option<Value>) -> Reply {
    let body = body.map(|b| b.to_string());
    app.request(method, path, Some(BEARER), body.as_deref())
        .await
}

async fn get(app: &TestApp, path: &str) -> Reply {
    call(app, Method::GET, path, None).await
}

async fn post(app: &TestApp, path: &str, body: Value) -> Reply {
    call(app, Method::POST, path, Some(body)).await
}

fn on_workbench(id: &str, holder: &str) -> Unit {
    let now = Utc::now();
    Unit {
        id: id.to_owned(),
        project_id: PROJECT.to_owned(),
        title: format!("title of {id}"),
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

fn in_factory(id: &str, factory_id: &str, state: UnitState) -> Unit {
    Unit {
        place: Place::Factory,
        holder: String::new(),
        factory_id: factory_id.to_owned(),
        line_id: LINE.to_owned(),
        node_id: "n1".to_owned(),
        state: Some(state),
        reason: "left as the line had it".to_owned(),
        ..on_workbench(id, "bob")
    }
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

fn factory(id: &str) -> Factory {
    let now = Utc::now();
    Factory {
        id: id.to_owned(),
        project_id: PROJECT.to_owned(),
        name: format!("factory {id}"),
        lines: vec![Line {
            automation_id: LINE.to_owned(),
            name: "Review".to_owned(),
            skills: Vec::new(),
        }],
        created_by: ME.to_owned(),
        created_at: now,
        updated_at: now,
    }
}

fn seeded(units: Vec<Unit>) -> TestApp {
    let app = TestApp::new();
    {
        let mut work = app.work.lock();
        work.projects = vec![project(PROJECT), project(OTHER_PROJECT)];
        work.factories.push(factory(FACTORY));
        work.units = units;
    }
    app
}

fn ids(reply: &Reply) -> Vec<String> {
    reply
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["id"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn opening_a_unit_puts_it_on_the_callers_workbench() {
    let app = seeded(Vec::new());
    let reply = post(
        &app,
        "/api/v1/units",
        json!({"project_id": PROJECT, "title": "Empty cart returns 500", "request": "Fix it", "branch": "fix/cart"}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let unit = reply.json();
    assert_eq!(unit["project_id"], PROJECT);
    assert_eq!(unit["title"], "Empty cart returns 500");
    assert_eq!(unit["request"], "Fix it");
    assert_eq!(unit["branch"], "fix/cart");
    assert_eq!(unit["place"], "workbench");
    assert_eq!(unit["holder"], ME);
    assert_eq!(unit["created_by"], ME);
    for empty in ["factory_id", "line_id", "node_id", "state", "reason"] {
        assert_eq!(unit[empty], "", "{empty}");
    }
    assert!(!unit["id"].as_str().unwrap().is_empty());

    let listed = get(&app, "/api/v1/units").await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(ids(&listed), vec![unit["id"].as_str().unwrap().to_owned()]);
}

#[rstest]
#[case(json!({}), StatusCode::BAD_REQUEST, "title is required")]
#[case(json!({"project_id": PROJECT, "title": ""}), StatusCode::BAD_REQUEST, "title is required")]
#[case(json!({"project_id": PROJECT, "title": "   "}), StatusCode::BAD_REQUEST, "title is required")]
#[case(json!({"project_id": PROJECT, "title": null, "request": "something"}), StatusCode::BAD_REQUEST, "title is required")]
#[case(json!({"title": "t"}), StatusCode::BAD_REQUEST, "project_id is required")]
#[case(json!({"project_id": "", "title": "t"}), StatusCode::BAD_REQUEST, "project_id is required")]
#[case(json!({"project_id": null, "title": "t"}), StatusCode::BAD_REQUEST, "project_id is required")]
#[case(json!({"project_id": "ghost", "title": "t"}), StatusCode::NOT_FOUND, "project not found")]
#[tokio::test]
async fn opening_a_unit_needs_a_title_and_a_known_project(
    #[case] body: Value,
    #[case] status: StatusCode,
    #[case] error: &str,
) {
    let app = seeded(Vec::new());
    let reply = post(&app, "/api/v1/units", body).await;
    assert_eq!(reply.status, status);
    assert_eq!(reply.error(), error);
    assert!(app.work.lock().units.is_empty());
}

#[rstest]
#[case("", &["mine", "in-f1", "in-f2", "elsewhere", "in-p2"])]
#[case("?place=workbench", &["mine", "elsewhere"])]
#[case("?place=factory", &["in-f1", "in-f2", "in-p2"])]
#[case("?factory_id=f1", &["in-f1"])]
#[case("?place=factory&factory_id=f2", &["in-f2"])]
#[case("?place=workbench&factory_id=f1", &[])]
#[case("?project_id=p1", &["mine", "in-f1", "in-f2"])]
#[case("?project_id=p2", &["elsewhere", "in-p2"])]
#[case("?project_id=p2&place=workbench", &["elsewhere"])]
#[case("?project_id=p2&factory_id=f1", &[])]
#[case("?project_id=ghost", &[])]
#[tokio::test]
async fn list_shows_the_callers_workbench_and_the_factories(
    #[case] query: &str,
    #[case] expected: &[&str],
) {
    let in_other = |unit: Unit| Unit {
        project_id: OTHER_PROJECT.to_owned(),
        ..unit
    };
    let app = seeded(vec![
        on_workbench("mine", ME),
        on_workbench("bobs", "bob"),
        in_factory("in-f1", "f1", UnitState::InProgress),
        in_factory("in-f2", "f2", UnitState::Stalled),
        in_other(on_workbench("elsewhere", ME)),
        in_other(in_factory("in-p2", "f9", UnitState::Waiting)),
    ]);
    let reply = get(&app, &format!("/api/v1/units{query}")).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(ids(&reply), expected);
}

#[tokio::test]
async fn list_rejects_an_unknown_place() {
    let app = TestApp::new();
    let reply = get(&app, "/api/v1/units?place=shelf").await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        reply.error(),
        "place must be workbench or factory (place: unknown value \"shelf\")"
    );
}

#[rstest]
#[case(Method::GET, "", None)]
#[case(Method::PUT, "", Some(json!({"title": "mine now"})))]
#[case(Method::POST, "/take", None)]
#[case(Method::POST, "/send", Some(json!({"factory_id": FACTORY, "line_id": LINE})))]
#[case(Method::POST, "/reject", Some(json!({"reason": "no"})))]
#[tokio::test]
async fn a_unit_on_someone_elses_workbench_and_an_unknown_unit_are_404(
    #[case] method: Method,
    #[case] action: &str,
    #[case] body: Option<Value>,
) {
    let app = seeded(vec![on_workbench("bobs", "bob")]);
    for id in ["bobs", "nope"] {
        let path = format!("/api/v1/units/{id}{action}");
        let reply = call(&app, method.clone(), &path, body.clone()).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(reply.error(), "unit of work not found");
    }
    let untouched = app.work.lock().units[0].clone();
    assert_eq!(untouched.holder, "bob");
    assert_eq!(untouched.title, "title of bobs");
    assert!(app.work.lock().handoffs.is_empty());
}

#[rstest]
#[case(UnitState::Stalled, StatusCode::OK)]
#[case(UnitState::Rejected, StatusCode::OK)]
#[case(UnitState::Waiting, StatusCode::OK)]
#[case(UnitState::InProgress, StatusCode::CONFLICT)]
#[case(UnitState::Done, StatusCode::CONFLICT)]
#[tokio::test]
async fn take_needs_a_stalled_rejected_or_waiting_unit(
    #[case] state: UnitState,
    #[case] expected: StatusCode,
) {
    let app = seeded(vec![in_factory("u1", FACTORY, state)]);
    let reply = post(&app, "/api/v1/units/u1/take", json!({})).await;
    assert_eq!(reply.status, expected);

    let stored = app.work.lock().units[0].clone();
    if expected == StatusCode::OK {
        let unit = reply.json();
        assert_eq!(unit["place"], "workbench");
        assert_eq!(unit["holder"], ME);
        assert_eq!(unit["reason"], "left as the line had it");
        for empty in ["factory_id", "line_id", "node_id", "state"] {
            assert_eq!(unit[empty], "", "{empty}");
        }
        assert!(stored.on_workbench_of(ME));

        let history = get(&app, "/api/v1/units/u1").await.json()["history"].clone();
        assert_eq!(history.as_array().unwrap().len(), 1);
        assert_eq!(history[0]["direction"], "take");
        assert_eq!(history[0]["user_id"], ME);
        assert_eq!(history[0]["unit_id"], "u1");
        assert_eq!(history[0]["factory_id"], FACTORY);
        assert_eq!(history[0]["line_id"], LINE);
        assert_eq!(history[0]["node_id"], "n1");
        assert_eq!(history[0]["state"], state.as_str());
        assert_eq!(history[0]["reason"], "left as the line had it");
    } else {
        assert_eq!(
            reply.error(),
            "unit of work is not stalled, rejected or waiting"
        );
        assert_eq!(stored.place, Place::Factory);
        assert_eq!(stored.state, Some(state));
        assert!(app.work.lock().handoffs.is_empty());
    }
}

#[tokio::test]
async fn take_refuses_a_unit_already_on_the_callers_workbench() {
    let app = seeded(vec![on_workbench("mine", ME)]);
    let reply = post(&app, "/api/v1/units/mine/take", json!({})).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn send_enters_the_line_in_progress_and_is_recorded() {
    let mut unit = on_workbench("mine", ME);
    unit.reason = "why it left last time".to_owned();
    let app = seeded(vec![unit]);
    let reply = post(
        &app,
        "/api/v1/units/mine/send",
        json!({"factory_id": FACTORY, "line_id": LINE}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    let unit = reply.json();
    assert_eq!(unit["place"], "factory");
    assert_eq!(unit["holder"], "");
    assert_eq!(unit["factory_id"], FACTORY);
    assert_eq!(unit["line_id"], LINE);
    assert_eq!(unit["node_id"], "");
    assert_eq!(unit["state"], "in_progress");
    assert_eq!(unit["reason"], "");

    let history = get(&app, "/api/v1/units/mine").await.json()["history"].clone();
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["direction"], "send");
    assert_eq!(history[0]["user_id"], ME);
    assert_eq!(history[0]["factory_id"], FACTORY);
    assert_eq!(history[0]["line_id"], LINE);
    assert_eq!(history[0]["state"], "in_progress");
}

#[rstest]
#[case("mine", json!({"factory_id": "nope", "line_id": LINE}), StatusCode::NOT_FOUND, "factory not found")]
#[case("mine", json!({"line_id": LINE}), StatusCode::NOT_FOUND, "factory not found")]
#[case("mine", json!({"factory_id": FACTORY, "line_id": "other"}), StatusCode::BAD_REQUEST, "line_id is not a line of this factory")]
#[case("mine", json!({"factory_id": "foreign", "line_id": LINE}), StatusCode::BAD_REQUEST, "factory belongs to another project")]
#[case("mine", json!({"factory_id": "foreign", "line_id": "other"}), StatusCode::BAD_REQUEST, "factory belongs to another project")]
#[case("mine", json!({"factory_id": FACTORY}), StatusCode::BAD_REQUEST, "line_id is not a line of this factory")]
#[case("sent", json!({"factory_id": FACTORY, "line_id": LINE}), StatusCode::CONFLICT, "unit of work is not on your workbench")]
#[tokio::test]
async fn send_refusals(
    #[case] id: &str,
    #[case] body: Value,
    #[case] status: StatusCode,
    #[case] error: &str,
) {
    let app = seeded(vec![
        on_workbench("mine", ME),
        in_factory("sent", FACTORY, UnitState::Rejected),
    ]);
    app.work.lock().factories.push(Factory {
        project_id: OTHER_PROJECT.to_owned(),
        ..factory("foreign")
    });
    let reply = post(&app, &format!("/api/v1/units/{id}/send"), body).await;
    assert_eq!(reply.status, status);
    assert_eq!(reply.error(), error);
    assert!(app.work.lock().handoffs.is_empty());
    assert!(app.work.lock().units[0].on_workbench_of(ME));
}

#[tokio::test]
async fn history_lists_the_handoffs_oldest_first() {
    let app = seeded(vec![on_workbench("mine", ME)]);
    let target = json!({"factory_id": FACTORY, "line_id": LINE});
    for (action, body) in [
        ("send", target.clone()),
        ("reject", json!({"reason": "no test for the empty cart"})),
        ("take", json!({})),
        ("send", target),
    ] {
        let reply = post(&app, &format!("/api/v1/units/mine/{action}"), body).await;
        assert_eq!(reply.status, StatusCode::OK, "{action}");
    }
    let unit = get(&app, "/api/v1/units/mine").await.json();
    let history = unit["history"].as_array().unwrap();
    let directions: Vec<&str> = history
        .iter()
        .map(|h| h["direction"].as_str().unwrap())
        .collect();
    assert_eq!(directions, ["send", "take", "send"]);
    assert_eq!(history[1]["state"], "rejected");
    assert_eq!(history[1]["reason"], "no test for the empty cart");
    assert_eq!(unit["state"], "in_progress");
    assert_eq!(unit["reason"], "");
}

#[tokio::test]
async fn edit_changes_only_the_given_fields() {
    let app = seeded(vec![on_workbench("mine", ME)]);
    let reply = call(
        &app,
        Method::PUT,
        "/api/v1/units/mine",
        Some(json!({"request": "Reject an empty cart", "branch": "fix/cart"})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    let unit = reply.json();
    assert_eq!(unit["title"], "title of mine");
    assert_eq!(unit["request"], "Reject an empty cart");
    assert_eq!(unit["branch"], "fix/cart");

    let reply = call(
        &app,
        Method::PUT,
        "/api/v1/units/mine",
        Some(json!({"title": "Empty cart"})),
    )
    .await;
    assert_eq!(reply.json()["title"], "Empty cart");
    assert_eq!(reply.json()["branch"], "fix/cart");
}

#[rstest]
#[case("mine", json!({"title": ""}), StatusCode::BAD_REQUEST, "title is required")]
#[case("mine", json!({"title": "  "}), StatusCode::BAD_REQUEST, "title is required")]
#[case("sent", json!({"title": "new"}), StatusCode::CONFLICT, "unit of work is not on your workbench")]
#[tokio::test]
async fn edit_refusals(
    #[case] id: &str,
    #[case] body: Value,
    #[case] status: StatusCode,
    #[case] error: &str,
) {
    let app = seeded(vec![
        on_workbench("mine", ME),
        in_factory("sent", FACTORY, UnitState::InProgress),
    ]);
    let reply = call(
        &app,
        Method::PUT,
        &format!("/api/v1/units/{id}"),
        Some(body),
    )
    .await;
    assert_eq!(reply.status, status);
    assert_eq!(reply.error(), error);
}

#[tokio::test]
async fn reject_turns_a_unit_in_progress_into_a_rejected_one() {
    let app = seeded(vec![in_factory("u1", FACTORY, UnitState::InProgress)]);
    let reply = post(
        &app,
        "/api/v1/units/u1/reject",
        json!({"reason": "names no acceptance criteria"}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    let unit = reply.json();
    assert_eq!(unit["place"], "factory");
    assert_eq!(unit["state"], "rejected");
    assert_eq!(unit["reason"], "names no acceptance criteria");
    assert_eq!(unit["factory_id"], FACTORY);
    assert!(app.work.lock().handoffs.is_empty());

    let taken = post(&app, "/api/v1/units/u1/take", json!({})).await;
    assert_eq!(taken.status, StatusCode::OK);
}

#[rstest]
#[case(json!({}))]
#[case(json!({"reason": ""}))]
#[case(json!({"reason": " "}))]
#[tokio::test]
async fn reject_needs_a_reason(#[case] body: Value) {
    let app = seeded(vec![in_factory("u1", FACTORY, UnitState::InProgress)]);
    let reply = post(&app, "/api/v1/units/u1/reject", body).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error(), "reason is required");
    assert_eq!(app.work.lock().units[0].state, Some(UnitState::InProgress));
}

#[rstest]
#[case(in_factory("u1", FACTORY, UnitState::Waiting))]
#[case(in_factory("u1", FACTORY, UnitState::Stalled))]
#[case(in_factory("u1", FACTORY, UnitState::Rejected))]
#[case(in_factory("u1", FACTORY, UnitState::Done))]
#[case(on_workbench("u1", ME))]
#[tokio::test]
async fn reject_refuses_a_unit_that_is_not_in_progress(#[case] unit: Unit) {
    let app = seeded(vec![unit.clone()]);
    let reply = post(&app, "/api/v1/units/u1/reject", json!({"reason": "no"})).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.error(), "unit of work is not in progress");
    assert_eq!(app.work.lock().units[0], unit);
}

#[tokio::test]
async fn projects_are_added_listed_and_deleted() {
    let app = TestApp::new();
    assert_eq!(get(&app, "/api/v1/projects").await.json(), json!([]));

    let reply = post(
        &app,
        "/api/v1/projects",
        json!({"repository": "  https://github.com/acme/shop.git "}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let shop = reply.json();
    let id = shop["id"].as_str().unwrap().to_owned();
    assert!(!id.is_empty());
    assert_eq!(shop["name"], "shop");
    assert_eq!(shop["repository"], "https://github.com/acme/shop.git");
    assert_eq!(shop["created_by"], ME);
    assert!(shop["created_at"].is_string());
    assert!(shop["updated_at"].is_string());
    assert_eq!(shop.as_object().unwrap().len(), 6);

    let reply = post(
        &app,
        "/api/v1/projects",
        json!({"repository": "git@github.com:acme/api.git", "name": " Billing API "}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let api = reply.json();
    assert_eq!(api["name"], "Billing API");

    let listed = get(&app, "/api/v1/projects").await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.json(), json!([shop, api]));

    let deleted = call(
        &app,
        Method::DELETE,
        &format!("/api/v1/projects/{id}"),
        None,
    )
    .await;
    assert_eq!(deleted.status, StatusCode::OK);
    assert_eq!(deleted.json(), json!({"status": "deleted"}));
    assert_eq!(get(&app, "/api/v1/projects").await.json(), json!([api]));
}

#[rstest]
#[case(json!({}), "repository is required")]
#[case(json!({"repository": null, "name": "Shop"}), "repository is required")]
#[case(json!({"repository": "   "}), "repository is required")]
#[case(json!({"repository": "http://github.com/acme/shop.git"}), REFUSED)]
#[case(json!({"repository": "file:///srv/git/shop.git"}), REFUSED)]
#[case(json!({"repository": "/srv/git/shop.git"}), REFUSED)]
#[case(json!({"repository": "ext::sh -c id"}), REFUSED)]
#[case(json!({"repository": "--upload-pack=id"}), REFUSED)]
#[tokio::test]
async fn a_project_needs_a_repository_git_can_clone_over_the_network(
    #[case] body: Value,
    #[case] error: &str,
) {
    let app = TestApp::new();
    let reply = post(&app, "/api/v1/projects", body).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error(), error);
    assert!(app.work.lock().projects.is_empty());
}

#[tokio::test]
async fn the_same_repository_cannot_be_added_twice() {
    let app = TestApp::new();
    let body = json!({"repository": "https://github.com/acme/shop.git"});
    assert_eq!(
        post(&app, "/api/v1/projects", body.clone()).await.status,
        StatusCode::CREATED
    );
    let reply = post(&app, "/api/v1/projects", body).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.error(), "project already added");
    assert_eq!(app.work.lock().projects.len(), 1);
}

#[tokio::test]
async fn an_unknown_project_is_404_on_delete() {
    let app = TestApp::new();
    let reply = call(&app, Method::DELETE, "/api/v1/projects/nope", None).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.error(), "project not found");
}

#[rstest]
#[case(vec![on_workbench("u1", "bob")], false)]
#[case(vec![in_factory("u1", FACTORY, UnitState::Done)], false)]
#[case(Vec::new(), true)]
#[tokio::test]
async fn a_project_holding_a_unit_or_a_factory_cannot_be_deleted(
    #[case] units: Vec<Unit>,
    #[case] with_factory: bool,
) {
    let app = seeded(units);
    if !with_factory {
        app.work.lock().factories.clear();
    }
    let path = format!("/api/v1/projects/{PROJECT}");
    let reply = call(&app, Method::DELETE, &path, None).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.error(), "project holds units of work or factories");
    assert_eq!(app.work.lock().projects.len(), 2);

    {
        let mut work = app.work.lock();
        work.units.clear();
        work.factories.clear();
    }
    let reply = call(&app, Method::DELETE, &path, None).await;
    assert_eq!(reply.status, StatusCode::OK);
    let left: Vec<String> = app
        .work
        .lock()
        .projects
        .iter()
        .map(|p| p.id.clone())
        .collect();
    assert_eq!(left, [OTHER_PROJECT]);
}

fn automation(id: &str, name: &str) -> AutomationRecord {
    AutomationRecord {
        id: id.to_owned(),
        name: name.to_owned(),
        ..AutomationRecord::default()
    }
}

#[tokio::test]
async fn factories_are_created_listed_read_and_deleted() {
    let app = TestApp::new();
    app.work.lock().projects = vec![project(PROJECT), project(OTHER_PROJECT)];
    app.store.lock().automations = vec![
        automation("a1", "Ticket validation"),
        automation("a2", "Review"),
    ];
    let reply = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "Product factory", "lines": ["a2", "a1"]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let created = reply.json();
    let id = created["id"].as_str().unwrap().to_owned();
    assert_eq!(created["project_id"], PROJECT);
    assert_eq!(created["name"], "Product factory");
    assert_eq!(created["created_by"], ME);
    assert_eq!(
        created["lines"],
        json!([
            {"automation_id": "a2", "name": "Review", "skills": []},
            {"automation_id": "a1", "name": "Ticket validation", "skills": []},
        ])
    );
    assert!(created["created_at"].is_string());
    assert!(created["updated_at"].is_string());

    let listed = get(&app, "/api/v1/factories").await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.json(), json!([created]));
    for (query, expected) in [
        (format!("?project_id={PROJECT}"), json!([created])),
        (format!("?project_id={OTHER_PROJECT}"), json!([])),
    ] {
        let listed = get(&app, &format!("/api/v1/factories{query}")).await;
        assert_eq!(listed.status, StatusCode::OK);
        assert_eq!(listed.json(), expected, "{query}");
    }

    let one = get(&app, &format!("/api/v1/factories/{id}")).await;
    assert_eq!(one.status, StatusCode::OK);
    assert_eq!(one.json(), created);

    let deleted = call(
        &app,
        Method::DELETE,
        &format!("/api/v1/factories/{id}"),
        None,
    )
    .await;
    assert_eq!(deleted.status, StatusCode::OK);
    assert_eq!(deleted.json(), json!({"status": "deleted"}));
    assert_eq!(get(&app, "/api/v1/factories").await.json(), json!([]));
}

#[tokio::test]
async fn a_factory_may_have_no_line() {
    let app = seeded(Vec::new());
    let reply = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "Empty"}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    assert_eq!(reply.json()["lines"], json!([]));
}

#[rstest]
#[case(json!({"project_id": PROJECT, "lines": ["a1"]}), StatusCode::BAD_REQUEST, "name is required")]
#[case(json!({"project_id": PROJECT, "name": " ", "lines": ["a1"]}), StatusCode::BAD_REQUEST, "name is required")]
#[case(json!({"project_id": PROJECT, "name": "F", "lines": ["a1", "ghost"]}), StatusCode::BAD_REQUEST, "unknown automation: ghost")]
#[case(json!({"project_id": PROJECT, "name": "F", "lines": ["a1", "a1"]}), StatusCode::BAD_REQUEST, "automation listed twice: a1")]
#[case(json!({"name": "F", "lines": ["a1"]}), StatusCode::BAD_REQUEST, "project_id is required")]
#[case(json!({"project_id": " ", "name": "F"}), StatusCode::BAD_REQUEST, "project_id is required")]
#[case(json!({"project_id": "ghost", "name": "F", "lines": ["a1"]}), StatusCode::NOT_FOUND, "project not found")]
#[tokio::test]
async fn factory_creation_refusals(
    #[case] body: Value,
    #[case] status: StatusCode,
    #[case] error: &str,
) {
    let app = TestApp::new();
    app.work.lock().projects = vec![project(PROJECT)];
    app.store.lock().automations = vec![automation("a1", "Review")];
    let reply = post(&app, "/api/v1/factories", body).await;
    assert_eq!(reply.status, status);
    assert_eq!(reply.error(), error);
    assert!(app.work.lock().factories.is_empty());
}

#[rstest]
#[case(Method::GET)]
#[case(Method::DELETE)]
#[tokio::test]
async fn an_unknown_factory_is_404(#[case] method: Method) {
    let app = TestApp::new();
    let reply = call(&app, method, "/api/v1/factories/nope", None).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.error(), "factory not found");
}

#[tokio::test]
async fn a_factory_holding_a_unit_cannot_be_deleted() {
    let app = seeded(vec![in_factory("u1", FACTORY, UnitState::Done)]);
    let path = format!("/api/v1/factories/{FACTORY}");
    let reply = call(&app, Method::DELETE, &path, None).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.error(), "factory holds units of work");
    assert_eq!(app.work.lock().factories.len(), 1);

    app.work.lock().units.clear();
    let reply = call(&app, Method::DELETE, &path, None).await;
    assert_eq!(reply.status, StatusCode::OK);
}

#[rstest]
#[case(Method::GET, "/api/v1/units", None, "failed to list units of work")]
#[case(Method::POST, "/api/v1/units", Some(json!({"project_id": PROJECT, "title": "t"})), "failed to get project")]
#[case(Method::GET, "/api/v1/units/mine", None, "failed to get unit of work")]
#[case(Method::PUT, "/api/v1/units/mine", Some(json!({"title": "t"})), "failed to update unit of work")]
#[case(
    Method::POST,
    "/api/v1/units/mine/take",
    None,
    "failed to take unit of work"
)]
#[case(Method::POST, "/api/v1/units/mine/send", Some(json!({"factory_id": FACTORY, "line_id": LINE})), "failed to get unit of work")]
#[case(Method::POST, "/api/v1/units/mine/reject", Some(json!({"reason": "no"})), "failed to reject unit of work")]
#[case(Method::GET, "/api/v1/factories", None, "failed to list factories")]
#[case(Method::POST, "/api/v1/factories", Some(json!({"project_id": PROJECT, "name": "F"})), "failed to get project")]
#[case(Method::GET, "/api/v1/projects", None, "failed to list projects")]
#[case(Method::POST, "/api/v1/projects", Some(json!({"repository": "git@example.com:acme/new.git"})), "failed to add project")]
#[case(
    Method::DELETE,
    "/api/v1/projects/p1",
    None,
    "failed to delete project"
)]
#[case(Method::GET, "/api/v1/factories/f1", None, "failed to get factory")]
#[case(
    Method::DELETE,
    "/api/v1/factories/f1",
    None,
    "failed to delete factory"
)]
#[tokio::test]
async fn store_failures_are_500(
    #[case] method: Method,
    #[case] path: &str,
    #[case] body: Option<Value>,
    #[case] error: &str,
) {
    let app = seeded(vec![on_workbench("mine", ME)]);
    app.work.fail.store(true, Ordering::SeqCst);
    let reply = call(&app, method, path, body).await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        reply.error(),
        format!("{error}: fake work store: database is down")
    );
}
