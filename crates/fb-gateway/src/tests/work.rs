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

async fn put(app: &TestApp, path: &str, body: Value) -> Reply {
    call(app, Method::PUT, path, Some(body)).await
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
        entries: Vec::new(),
        exits: Vec::new(),
        lines: vec![Line {
            at: None,
            kind: fb_storage::LineKind::Workflow,
            body: String::new(),
            harness: None,
            model: String::new(),
            router: None,
            automation_id: LINE.to_owned(),
            name: "Review".to_owned(),
            skills: Vec::new(),
            next: Vec::new(),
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

fn requested(id: &str, factory_id: &str, request: &str, state: UnitState) -> Unit {
    Unit {
        request: request.to_owned(),
        ..in_factory(id, factory_id, state)
    }
}

#[rstest]
#[case("", &["old", "mid", "new", "other"])]
#[case("?newest_first=true", &["other", "new", "mid", "old"])]
#[case("?newest_first=true&limit=2", &["other", "new"])]
#[case("?newest_first=true&limit=2&offset=2", &["mid", "old"])]
#[case("?q=DARK", &["old", "other"])]
#[case("?q=dark&factory_id=f1", &["old"])]
#[case("?q=100%25", &[])]
#[case("?q=title%20of%20mid", &["mid"])]
#[case("?state=done", &["old", "other"])]
#[case("?state=done&q=dark&factory_id=f2", &["other"])]
#[case("?since=2026-12-08T00:00:00Z", &["mid", "new", "other"])]
#[case("?newest_first=true&state=done&since=2026-12-01T00:00:00Z&limit=1", &["other"])]
#[tokio::test]
async fn list_searches_the_requests_of_the_factories(
    #[case] query: &str,
    #[case] expected: &[&str],
) {
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-09T12:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let dated = |unit: Unit, ago: chrono::Duration| Unit {
        created_at: now - ago,
        updated_at: now - ago,
        ..unit
    };
    let app = seeded(vec![
        dated(
            requested("old", "f1", "Add a dark mode toggle", UnitState::Done),
            chrono::Duration::days(300),
        ),
        dated(
            requested("mid", "f1", "Fix the cart", UnitState::Stalled),
            chrono::Duration::days(1),
        ),
        dated(
            requested("new", "f1", "Rename Projects", UnitState::InProgress),
            chrono::Duration::hours(2),
        ),
        dated(
            requested("other", "f2", "Dark theme for emails", UnitState::Done),
            chrono::Duration::hours(1),
        ),
    ]);
    let reply = get(&app, &format!("/api/v1/units{query}")).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(ids(&reply), expected);
}

#[rstest]
#[case(
    "?state=finished",
    "state must be in_progress, waiting, stalled, rejected or done"
)]
#[case("?since=yesterday", "since must be an RFC 3339 time")]
#[case("?limit=0", "limit must be between 1 and 100")]
#[case("?limit=101", "limit must be between 1 and 100")]
#[case("?limit=many", "limit must be between 1 and 100")]
#[case("?offset=-1", "offset must be 0 or more")]
#[case("?newest_first=maybe", "newest_first must be true or false")]
#[tokio::test]
async fn list_rejects_a_search_it_cannot_read(#[case] query: &str, #[case] error: &str) {
    let app = TestApp::new();
    let reply = get(&app, &format!("/api/v1/units{query}")).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error(), error);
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
#[case(Method::GET, "/journal", None)]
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
            {"automation_id": "a2", "name": "Review", "kind": "workflow", "body": "", "harness": null, "model": "", "router": null, "at": null, "next": [], "skills": []},
            {"automation_id": "a1", "name": "Ticket validation", "kind": "workflow", "body": "", "harness": null, "model": "", "router": null, "at": null, "next": [], "skills": []},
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

#[tokio::test]
async fn a_factory_is_created_with_entries_that_get_an_id() {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![automation("a1", "Review")];
    let reply = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "lines": ["a1"], "entries": [
            {"kind": "sentry", "name": "  Sentry errors "},
            {"kind": "manual", "name": "Product team"},
        ]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let entries = reply.json()["entries"].clone();
    assert_eq!(entries[0]["kind"], "sentry");
    assert_eq!(entries[0]["name"], "Sentry errors");
    assert!(!entries[0]["id"].as_str().unwrap().is_empty());
    let id = entries[1]["id"].as_str().unwrap();
    assert!(!id.is_empty());
    assert_eq!(
        entries[1],
        json!({"id": id, "kind": "manual", "name": "Product team", "line_id": "", "detached": false, "form": null, "at": null})
    );
}

#[tokio::test]
async fn an_entry_names_the_line_it_feeds_and_the_line_must_be_listed() {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![automation(LINE, "Review"), automation("a2", "Code")];
    let created = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "lines": [LINE, "a2"], "entries": [
            {"kind": "sentry", "name": "Sentry errors", "line_id": "a2"},
            {"kind": "manual", "name": "Product team"},
        ]}),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED);
    let entries = created.json()["entries"].clone();
    assert_eq!(entries[0]["line_id"], "a2");
    assert_eq!(entries[1]["line_id"], "");

    for (path, method) in [
        ("/api/v1/factories".to_owned(), Method::POST),
        (format!("/api/v1/factories/{FACTORY}"), Method::PUT),
    ] {
        let body = json!({"project_id": PROJECT, "name": "F", "lines": [LINE], "entries": [
            {"kind": "sentry", "name": "Sentry errors", "line_id": "a2"},
        ]});
        let reply = call(&app, method, &path, Some(body)).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        assert_eq!(reply.error(), "entry feeds an unknown line: a2");
    }
}

#[tokio::test]
async fn the_harnesses_come_with_their_models() {
    let app = TestApp::new();
    let reply = app.get("/api/v1/harnesses").await;
    assert_eq!(reply.status, StatusCode::OK);
    let list = reply.json();
    let ids: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["claude_code", "codex", "gemini_cli"]);
    assert_eq!(list[0]["label"], "Claude Code");
    assert_eq!(list[0]["models"][0]["id"], "claude-opus-5-5");
    assert_eq!(list[0]["models"][0]["label"], "Opus 5.5");
    assert!(
        list[0]["models"][0]["note"]
            .as_str()
            .is_some_and(|note| !note.is_empty())
    );
    let haiku = &list[0]["models"][3];
    assert_eq!(
        (
            haiku["id"].as_str(),
            haiku["cost"].as_u64(),
            haiku["intelligence"].as_u64()
        ),
        (Some("claude-haiku-5-5"), Some(1), Some(1))
    );
    assert_eq!(list[0]["models"][0]["cost"], 3);
    assert_eq!(list[0]["models"][0]["intelligence"], 3);
}

#[tokio::test]
async fn script_and_agent_lines_get_an_id_and_entries_follow_it() {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![automation(LINE, "Review")];
    let created = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "lines": [
            {"kind": "script", "id": "new:1", "name": "Lint", "body": "make lint"},
            LINE,
            {"id": "new:2", "kind": "agent", "name": "Triage", "body": "Sort it", "harness": "claude_code", "model": "claude-fable-5-2"},
        ], "entries": [{"kind": "manual", "name": "Team", "line_id": "new:1"}]}),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED);
    let body = created.json();
    let lines = body["lines"].as_array().unwrap();
    assert_eq!(lines[0]["kind"], "script");
    assert_eq!(lines[0]["body"], "make lint");
    assert_eq!(lines[1]["kind"], "workflow");
    assert_eq!(lines[2]["harness"], "claude_code");
    assert_eq!(lines[2]["model"], "claude-fable-5-2");
    assert_ne!(lines[0]["automation_id"], "new:1");
    assert_eq!(body["entries"][0]["line_id"], lines[0]["automation_id"]);
}

#[rstest]
#[case(json!({"id": "new:1", "kind": "agent", "name": "Triage"}), "an agent line needs a harness")]
#[case(json!({"id": "new:1", "kind": "agent", "name": "Triage", "harness": "cursor"}), "harness must be claude_code, codex or gemini_cli (harness: unknown value \"cursor\")")]
#[case(json!({"id": "new:1", "kind": "agent", "name": "Triage", "harness": "codex", "model": "claude-opus-5-5"}), "model \"claude-opus-5-5\" is not offered by codex")]
#[case(json!({"id": "new:1", "kind": "script", "name": "Lint", "harness": "codex"}), "only an agent line names a harness or a model")]
#[case(json!({"id": "new:1", "kind": "script", "name": " "}), "line name is required")]
#[case(json!({"id": "new:1", "kind": "shell", "name": "x"}), "line kind must be workflow, script, agent or router (kind: unknown value \"shell\")")]
#[tokio::test]
async fn an_invalid_custom_line_is_refused(#[case] line: serde_json::Value, #[case] message: &str) {
    let app = seeded(Vec::new());
    let reply = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "lines": [line]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error(), message);
}

#[tokio::test]
async fn nodes_come_back_where_they_were_placed_within_bounds() {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![automation(LINE, "Review")];
    let created = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F",
            "lines": [{"id": LINE, "x": 320, "y": 80}],
            "entries": [{"kind": "manual", "name": "Team", "x": -5, "y": 7},
                        {"kind": "sentry", "name": "Sentry", "x": 4}],
            "exits": [{"kind": "merge", "name": "Merge", "x": 999999, "y": -999999}]}),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED);
    let body = created.json();
    assert_eq!(body["lines"][0]["at"], json!({"x": 320, "y": 80}));
    assert_eq!(body["entries"][0]["at"], json!({"x": -5, "y": 7}));
    assert_eq!(body["entries"][1]["at"], json!(null));
    assert_eq!(body["exits"][0]["at"], json!({"x": 100000, "y": -100000}));
}

#[tokio::test]
async fn an_exit_names_the_lines_that_feed_it_and_they_must_be_listed() {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![automation(LINE, "Review"), automation("a2", "Code")];
    let created = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "lines": [LINE, "a2"],
            "exits": [{"kind": "merge", "name": "Merge", "line_ids": ["a2", LINE]}]}),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.error());
    let body = created.json();
    assert_eq!(body["exits"][0]["line_ids"], json!(["a2", LINE]));
    assert!(body["exits"][0].get("line_id").is_none());
    let id = body["id"].as_str().unwrap();
    let read = get(&app, &format!("/api/v1/factories/{id}")).await;
    assert_eq!(read.json(), body);

    let refused = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "lines": [LINE],
            "exits": [{"kind": "merge", "name": "Merge", "line_ids": [LINE, "a2"]}]}),
    )
    .await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    assert_eq!(refused.error(), "exit feeds an unknown line: a2");
}

#[rstest]
#[case(json!({"line_id": LINE}), json!([LINE]))]
#[case(json!({"line_id": ""}), json!([]))]
#[case(json!({"line_id": null}), json!([]))]
#[case(json!({}), json!([]))]
#[case(json!({"line_ids": null, "line_id": LINE}), json!([LINE]))]
#[case(json!({"line_ids": [], "line_id": LINE}), json!([]))]
#[case(json!({"line_ids": ["a2"], "line_id": LINE}), json!(["a2"]))]
#[tokio::test]
async fn an_exit_still_reads_the_single_line_it_used_to_name(
    #[case] feed: Value,
    #[case] expected: Value,
) {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![automation(LINE, "Review"), automation("a2", "Code")];
    let mut exit = json!({"kind": "merge", "name": "Merge"});
    for (key, value) in feed.as_object().unwrap() {
        exit[key] = value.clone();
    }
    let created = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "lines": [LINE, "a2"], "exits": [exit]}),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.error());
    assert_eq!(created.json()["exits"][0]["line_ids"], expected);
}

#[rstest]
#[case(json!({"line_ids": [LINE, LINE]}), "exit feeds a line twice: a1")]
#[case(json!({"line_ids": [LINE], "detached": true}), "an exit cannot be disconnected and fed by a line")]
#[case(json!({"line_id": LINE, "detached": true}), "an exit cannot be disconnected and fed by a line")]
#[case(json!({"line_ids": ["ghost"]}), "exit feeds an unknown line: ghost")]
#[tokio::test]
async fn an_exit_fed_in_a_way_the_rules_refuse_is_a_bad_request(
    #[case] feed: Value,
    #[case] error: &str,
) {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![automation(LINE, "Review")];
    let mut exit = json!({"kind": "merge", "name": "Merge"});
    for (key, value) in feed.as_object().unwrap() {
        exit[key] = value.clone();
    }
    let reply = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "lines": [LINE], "exits": [exit.clone()]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error(), error);
    let before = app.work.lock().factories.clone();
    let revised = put(
        &app,
        &format!("/api/v1/factories/{FACTORY}"),
        json!({"name": "F", "lines": [LINE], "exits": [exit]}),
    )
    .await;
    assert_eq!(revised.status, StatusCode::BAD_REQUEST);
    assert_eq!(revised.error(), error);
    assert_eq!(app.work.lock().factories, before);
}

#[tokio::test]
async fn an_exit_fed_by_new_lines_follows_the_ids_the_server_gives() {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![automation(LINE, "Review")];
    let created = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "lines": [
            LINE,
            {"id": "new:1", "kind": "script", "name": "Lint", "body": "make lint"},
            {"id": "new:2", "kind": "script", "name": "Fix", "body": "make fix"}
        ], "exits": [{"kind": "merge", "name": "Merge", "line_ids": ["new:2", LINE, "new:1"]}]}),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.error());
    let body = created.json();
    let lint = body["lines"][1]["automation_id"].as_str().unwrap();
    let fix = body["lines"][2]["automation_id"].as_str().unwrap();
    assert_ne!(lint, "new:1");
    assert_eq!(body["exits"][0]["line_ids"], json!([fix, LINE, lint]));
}

#[tokio::test]
async fn exits_are_stored_in_order_and_checked_like_entries() {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![automation(LINE, "Review")];
    let created = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "exits": [
            {"kind": "pull_request", "name": " Open a pull request "},
            {"kind": "message", "name": "Tell the team"},
        ]}),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED);
    let exits = created.json()["exits"].clone();
    assert_eq!(exits[0]["kind"], "pull_request");
    assert_eq!(exits[0]["name"], "Open a pull request");
    assert!(!exits[0]["id"].as_str().unwrap().is_empty());
    let id = exits[1]["id"].as_str().unwrap();
    assert!(!id.is_empty());
    assert_eq!(
        exits[1],
        json!({"id": id, "kind": "message", "name": "Tell the team", "line_ids": [], "detached": false, "harness": null, "model": "", "body": "", "at": null})
    );

    let revised = put(
        &app,
        &format!("/api/v1/factories/{FACTORY}"),
        json!({"name": "F", "lines": [LINE], "exits": [{"kind": "merge", "name": "Merge"}]}),
    )
    .await;
    assert_eq!(revised.status, StatusCode::OK);
    assert_eq!(revised.json()["exits"][0]["kind"], "merge");
}

#[rstest]
#[case(json!({"kind": "deploy", "name": "Ship"}), "exit kind must be message, merge or pull_request (kind: unknown value \"deploy\")")]
#[case(json!({"kind": "merge", "name": " "}), "exit name is required")]
#[case(json!({"kind": "merge", "name": "é".repeat(61)}), "exit name must be at most 60 characters")]
#[tokio::test]
async fn an_invalid_exit_is_refused_on_create_and_revise(#[case] exit: Value, #[case] error: &str) {
    let app = seeded(Vec::new());
    let before = app.work.lock().factories.clone();
    let reply = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "exits": [exit.clone()]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error(), error);
    let reply = put(
        &app,
        &format!("/api/v1/factories/{FACTORY}"),
        json!({"name": "F", "exits": [exit]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error(), error);
    assert_eq!(app.work.lock().factories, before);
}

#[rstest]
#[case(json!({"kind": "jira", "name": "Backlog"}), "entry kind must be manual, github, linear, notion or sentry (kind: unknown value \"jira\")")]
#[case(json!({"kind": "manual", "name": " "}), "entry name is required")]
#[case(json!({"kind": "manual"}), "entry name is required")]
#[case(json!({"kind": "manual", "name": "é".repeat(61)}), "entry name must be at most 60 characters")]
#[tokio::test]
async fn an_invalid_entry_is_refused_on_create_and_revise(
    #[case] entry: Value,
    #[case] error: &str,
) {
    let app = seeded(Vec::new());
    let before = app.work.lock().factories.clone();
    let reply = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "entries": [entry.clone()]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error(), error);
    let reply = put(
        &app,
        &format!("/api/v1/factories/{FACTORY}"),
        json!({"name": "F", "entries": [entry]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error(), error);
    assert_eq!(app.work.lock().factories, before);
}

#[tokio::test]
async fn a_factory_is_revised_as_a_whole() {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![
        automation(LINE, "Review"),
        automation("a2", "Ticket validation"),
    ];
    let reply = put(
        &app,
        &format!("/api/v1/factories/{FACTORY}"),
        json!({"name": "Renamed", "lines": ["a2", LINE], "entries": [
            {"kind": "linear", "name": "Backlog"}
        ]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    let revised = reply.json();
    assert_eq!(revised["name"], "Renamed");
    assert_eq!(revised["entries"][0]["name"], "Backlog");
    let lines: Vec<&str> = revised["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["automation_id"].as_str().unwrap())
        .collect();
    assert_eq!(lines, ["a2", LINE]);
    let read = get(&app, &format!("/api/v1/factories/{FACTORY}")).await;
    assert_eq!(read.json(), revised);
}

#[rstest]
#[case(json!({"lines": [LINE]}), StatusCode::BAD_REQUEST, "name is required")]
#[case(json!({"name": " ", "lines": [LINE]}), StatusCode::BAD_REQUEST, "name is required")]
#[case(json!({"name": "F", "lines": [LINE, "ghost"]}), StatusCode::BAD_REQUEST, "unknown automation: ghost")]
#[case(json!({"name": "F", "lines": [LINE, LINE]}), StatusCode::BAD_REQUEST, "automation listed twice: a1")]
#[case(json!({"name": "F", "lines": [{"kind": "script", "id": "", "name": "Lint", "body": "make lint"}]}), StatusCode::BAD_REQUEST, "a line needs an id")]
#[case(json!({"name": "F", "entries": [{"id": "x", "kind": "manual", "name": "A"}, {"id": "x", "kind": "manual", "name": "B"}], "lines": [LINE]}), StatusCode::BAD_REQUEST, "entry is not in this factory: x")]
#[case(json!({"name": "F", "exits": [{"id": "y", "kind": "merge", "name": "A"}], "lines": [LINE]}), StatusCode::BAD_REQUEST, "exit is not in this factory: y")]
#[tokio::test]
async fn a_revision_is_checked_before_anything_changes(
    #[case] body: Value,
    #[case] status: StatusCode,
    #[case] error: &str,
) {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![automation(LINE, "Review")];
    let before = app.work.lock().factories.clone();
    let reply = put(&app, &format!("/api/v1/factories/{FACTORY}"), body).await;
    assert_eq!(reply.status, status);
    assert_eq!(reply.error(), error);
    assert_eq!(app.work.lock().factories, before);
}

#[tokio::test]
async fn revising_an_unknown_factory_is_404() {
    let app = TestApp::new();
    let reply = put(&app, "/api/v1/factories/nope", json!({"name": "F"})).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.error(), "factory not found");
}

#[tokio::test]
async fn a_revision_cannot_remove_a_line_that_holds_a_unit() {
    let app = seeded(vec![in_factory("u1", FACTORY, UnitState::InProgress)]);
    app.store.lock().automations = vec![automation("a2", "Ticket validation")];
    let before = app.work.lock().factories.clone();
    let reply = put(
        &app,
        &format!("/api/v1/factories/{FACTORY}"),
        json!({"name": "F", "lines": ["a2"]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.error(), "a removed line or exit holds units of work");
    assert_eq!(app.work.lock().factories, before);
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

fn with_entry(app: &TestApp, id: &str, kind: fb_storage::EntryKind, line_id: &str) {
    let mut work = app.work.lock();
    work.factories[0].entries.push(fb_storage::Entry {
        id: id.to_owned(),
        kind,
        name: format!("entry {id}"),
        line_id: line_id.to_owned(),
        detached: false,
        form: None,
        at: None,
    });
}

fn requests(factory_id: &str, entry_id: &str) -> String {
    format!("/api/v1/factories/{factory_id}/entries/{entry_id}/requests")
}

#[tokio::test]
async fn an_entry_receives_a_request_as_a_unit_in_its_line() {
    let app = seeded(Vec::new());
    with_entry(&app, "e1", fb_storage::EntryKind::Manual, LINE);
    let text = "Customers get a 500\non an empty cart.";
    let reply = post(&app, &requests(FACTORY, "e1"), json!({"text": text})).await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let unit = reply.json();
    assert_eq!(unit["title"], "Customers get a 500");
    assert_eq!(unit["request"], text);
    assert_eq!(unit["place"], "factory");
    assert_eq!(unit["factory_id"], FACTORY);
    assert_eq!(unit["line_id"], LINE);
    assert_eq!(unit["state"], "in_progress");
    assert_eq!(unit["project_id"], PROJECT);
    assert_eq!(unit["created_by"], ME);

    let id = unit["id"].as_str().unwrap();
    let journal = get(&app, &format!("/api/v1/units/{id}/journal")).await;
    assert_eq!(journal.status, StatusCode::OK);
    let records = journal.json();
    assert_eq!(records.as_array().unwrap().len(), 1);
    assert_eq!(records[0]["kind"], "received");
    assert_eq!(records[0]["actor"], "entry e1 (manual)");
    assert_eq!(records[0]["text"], text);
    assert_eq!(records[0]["line_id"], LINE);
    assert_eq!(records[0]["to_state"], "in_progress");
    assert_eq!(records[0]["from_state"], "");
    assert!(records[0]["at"].as_str().is_some());
}

#[tokio::test]
async fn an_entry_that_feeds_no_line_gives_the_request_to_the_first_one() {
    let app = seeded(Vec::new());
    with_entry(&app, "e1", fb_storage::EntryKind::Sentry, "");
    let reply = post(&app, &requests(FACTORY, "e1"), json!({"text": "boom"})).await;
    assert_eq!(reply.status, StatusCode::CREATED);
    assert_eq!(reply.json()["line_id"], LINE);
}

#[rstest]
#[case(FACTORY, "e1", json!({}), StatusCode::BAD_REQUEST, "text is required")]
#[case(FACTORY, "e1", json!({"text": "  \n"}), StatusCode::BAD_REQUEST, "text is required")]
#[case(FACTORY, "e1", json!({"text": null}), StatusCode::BAD_REQUEST, "text is required")]
#[case(FACTORY, "nope", json!({"text": "x"}), StatusCode::NOT_FOUND, "entry not found")]
#[case("nope", "e1", json!({"text": "x"}), StatusCode::NOT_FOUND, "factory not found")]
#[tokio::test]
async fn a_request_is_refused_without_text_entry_or_factory(
    #[case] factory_id: &str,
    #[case] entry_id: &str,
    #[case] body: Value,
    #[case] status: StatusCode,
    #[case] error: &str,
) {
    let app = seeded(Vec::new());
    with_entry(&app, "e1", fb_storage::EntryKind::Manual, LINE);
    let reply = post(&app, &requests(factory_id, entry_id), body).await;
    assert_eq!(reply.status, status);
    assert_eq!(reply.error(), error);
    assert!(app.work.lock().units.is_empty());
    assert!(app.work.lock().records.is_empty());
}

#[tokio::test]
async fn a_text_over_the_limit_is_refused_not_cut() {
    let app = seeded(Vec::new());
    with_entry(&app, "e1", fb_storage::EntryKind::Manual, LINE);
    let reply = post(
        &app,
        &requests(FACTORY, "e1"),
        json!({"text": "x".repeat(fb_storage::MAX_RECORD_TEXT + 1)}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert!(reply.error().contains("longer than"));
    assert!(app.work.lock().units.is_empty());
}

#[tokio::test]
async fn a_factory_with_no_line_cannot_receive() {
    let app = seeded(Vec::new());
    with_entry(&app, "e1", fb_storage::EntryKind::Manual, "");
    app.work.lock().factories[0].lines.clear();
    let reply = post(&app, &requests(FACTORY, "e1"), json!({"text": "x"})).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.error(), "factory has no line");
}

#[tokio::test]
async fn the_journal_follows_a_unit_through_open_send_reject_and_take() {
    let app = seeded(Vec::new());
    let opened = post(
        &app,
        "/api/v1/units",
        json!({"project_id": PROJECT, "title": "Cart", "request": "Fix the cart"}),
    )
    .await;
    let id = opened.json()["id"].as_str().unwrap().to_owned();
    post(
        &app,
        &format!("/api/v1/units/{id}/send"),
        json!({"factory_id": FACTORY, "line_id": LINE}),
    )
    .await;
    post(
        &app,
        &format!("/api/v1/units/{id}/reject"),
        json!({"reason": "no criteria"}),
    )
    .await;
    post(&app, &format!("/api/v1/units/{id}/take"), json!({})).await;

    let records = get(&app, &format!("/api/v1/units/{id}/journal"))
        .await
        .json();
    let kinds: Vec<&str> = records
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["opened", "sent", "state", "taken"]);
    assert_eq!(records[0]["text"], "Fix the cart");
    assert_eq!(records[2]["actor"], ME);
    assert_eq!(records[2]["text"], "no criteria");
    assert_eq!(records[2]["from_state"], "in_progress");
    assert_eq!(records[2]["to_state"], "rejected");
    assert_eq!(records[3]["from_state"], "rejected");
    assert_eq!(records[3]["to_state"], "");
}

#[tokio::test]
async fn the_journal_of_an_unknown_unit_is_404_and_a_store_failure_is_500() {
    let app = seeded(vec![in_factory("u1", FACTORY, UnitState::InProgress)]);
    assert_eq!(
        get(&app, "/api/v1/units/nope/journal").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&app, "/api/v1/units/u1/journal").await.json(),
        json!([])
    );
    app.work
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        get(&app, "/api/v1/units/u1/journal").await.status,
        StatusCode::INTERNAL_SERVER_ERROR
    );
}

#[tokio::test]
async fn the_runs_of_a_unit_are_given_oldest_first_with_their_meter() {
    let app = seeded(vec![in_factory("u1", FACTORY, UnitState::InProgress)]);
    app.work.lock().runs.push(fb_storage::UnitRun {
        id: "r1".into(),
        unit_id: "u1".into(),
        factory_id: FACTORY.into(),
        line_id: LINE.into(),
        line_name: "Coder".into(),
        exit_id: String::new(),
        model: "claude-haiku-5-5".into(),
        status: fb_storage::RunStatus::Running,
        paused: false,
        activity: "Thinking".into(),
        sandbox_id: "secret-box".into(),
        given: fb_storage::Given {
            answer: "secret-answer".into(),
            changes: "secret-diff".into(),
            ..fb_storage::Given::default()
        },
        meter: fb_workbench::Meter {
            turns: 3,
            ..fb_workbench::Meter::default()
        },
        error: String::new(),
        started_at: chrono::Utc::now(),
        ended_at: None,
    });

    let got = get(&app, "/api/v1/units/u1/runs").await;

    assert_eq!(got.status, StatusCode::OK);
    let run = got.json()[0].clone();
    assert_eq!(run["status"], "running");
    assert_eq!(run["turns"], 3);
    assert_eq!(run["cost_usd"], Value::Null);
    assert_eq!(run["ended_at"], Value::Null);
    assert!(run.get("sandbox_id").is_none());
    assert!(run.get("given").is_none());
}

#[tokio::test]
async fn a_run_is_replayed_unless_the_unit_is_in_progress() {
    let app = seeded(vec![
        in_factory("u1", FACTORY, UnitState::Stalled),
        in_factory("u2", FACTORY, UnitState::InProgress),
    ]);
    for unit in ["u1", "u2"] {
        app.work.lock().runs.push(fb_storage::UnitRun {
            id: format!("run-{unit}"),
            unit_id: unit.into(),
            factory_id: FACTORY.into(),
            line_id: LINE.into(),
            line_name: "Coder".into(),
            exit_id: String::new(),
            model: String::new(),
            status: fb_storage::RunStatus::Failed,
            paused: false,
            activity: String::new(),
            sandbox_id: String::new(),
            given: fb_storage::Given::default(),
            meter: fb_workbench::Meter::default(),
            error: String::new(),
            started_at: chrono::Utc::now(),
            ended_at: None,
        });
    }
    let replay = |path: &'static str| call(&app, Method::POST, path, None);

    let done = replay("/api/v1/units/u1/runs/run-u1/replay").await;
    assert_eq!(done.status, StatusCode::OK);
    assert_eq!(done.json()["state"], "in_progress");
    let busy = replay("/api/v1/units/u2/runs/run-u2/replay").await;
    assert_eq!(busy.status, StatusCode::CONFLICT);
    let other = replay("/api/v1/units/u1/runs/run-u2/replay").await;
    assert_eq!(other.status, StatusCode::CONFLICT);
    let unknown = replay("/api/v1/units/u9/runs/run-u1/replay").await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_unit_is_continued_only_when_it_is_waiting() {
    let app = seeded(vec![
        in_factory("u1", FACTORY, UnitState::Waiting),
        in_factory("u2", FACTORY, UnitState::InProgress),
    ]);
    let go = |path: &'static str| call(&app, Method::POST, path, None);

    let done = go("/api/v1/units/u1/continue").await;
    assert_eq!(done.status, StatusCode::OK);
    assert_eq!(done.json()["state"], "in_progress");
    let busy = go("/api/v1/units/u2/continue").await;
    assert_eq!(busy.status, StatusCode::CONFLICT);
    let unknown = go("/api/v1/units/u9/continue").await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_runs_of_an_unknown_unit_are_404_and_a_store_failure_is_500() {
    let app = seeded(vec![in_factory("u1", FACTORY, UnitState::InProgress)]);
    assert_eq!(
        get(&app, "/api/v1/units/nope/runs").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(get(&app, "/api/v1/units/u1/runs").await.json(), json!([]));
    app.work
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        get(&app, "/api/v1/units/u1/runs").await.status,
        StatusCode::INTERNAL_SERVER_ERROR
    );
}

fn routing(lines: Vec<Value>) -> Value {
    json!({"name": "Routed", "lines": lines})
}

fn json_router_line(to: &[&str], otherwise: &[&str]) -> Value {
    json!({
        "id": "new:r", "kind": "router", "name": "Triage",
        "router": {
            "mode": "json",
            "routes": [{
                "name": "bug",
                "condition": {"path": "kind", "op": "equals", "value": "bug"},
                "to": to,
                "keep": ["title"]
            }],
            "otherwise": otherwise
        }
    })
}

#[tokio::test]
async fn a_router_line_is_stored_with_its_routes_and_its_targets_follow_new_ids() {
    let app = seeded(Vec::new());
    app.work.lock().projects.truncate(1);
    let body = routing(vec![
        json_router_line(&["new:s"], &["new:s"]),
        json!({"id": "new:s", "kind": "script", "name": "Fix", "body": "make fix"}),
    ]);
    let mut full = body;
    full["project_id"] = json!(PROJECT);
    let reply = post(&app, "/api/v1/factories", full).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.error());
    let lines = reply.json()["lines"].clone();
    let script = lines[1]["automation_id"].as_str().unwrap();
    assert_eq!(lines[0]["kind"], "router");
    assert_eq!(lines[0]["router"]["mode"], "json");
    assert_eq!(lines[0]["router"]["routes"][0]["to"], json!([script]));
    assert_eq!(lines[0]["router"]["routes"][0]["keep"], json!(["title"]));
    assert_eq!(lines[0]["router"]["otherwise"], json!([script]));
    assert_ne!(script, "new:s");
}

#[tokio::test]
async fn an_agent_router_needs_a_harness_and_a_json_router_none() {
    let app = seeded(Vec::new());
    let agent = |harness: &str| {
        json!({
            "project_id": PROJECT, "name": "R",
            "lines": [{
                "id": "new:r", "kind": "router", "name": "Triage", "body": "Pick the routes",
                "harness": harness, "model": "",
                "router": {"mode": "agent", "routes": [
                    {"name": "go", "when": "it is ready", "to": ["new:s"]}
                ]}
            }, {"id": "new:s", "kind": "script", "name": "Go", "body": "make go"}]
        })
    };
    assert_eq!(
        post(&app, "/api/v1/factories", agent("codex")).await.status,
        StatusCode::CREATED
    );
    let refused = post(&app, "/api/v1/factories", agent("")).await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    assert_eq!(refused.error(), "an agent line needs a harness");
}

#[rstest]
#[case(json!({"id": "new:t", "kind": "router", "name": "T"}), "a router line needs its router")]
#[case(json!({"id": "new:t", "kind": "script", "name": "T", "router": {"mode": "json"}}), "only a router line has routes")]
#[case(json!({"id": "new:t", "kind": "router", "name": "T", "router": {"mode": "both"}}), "router mode must be agent or json (mode: unknown value \"both\")")]
#[case(json!({"id": "new:t", "kind": "router", "name": "T", "router": {"mode": "json", "routes": [{"name": "r", "to": ["x"]}]}}), "route \"r\" needs a condition")]
#[case(json!({"id": "new:t", "kind": "router", "name": "T", "router": {"mode": "json", "routes": [{"name": "r", "condition": {"path": "a..b", "op": "exists"}, "to": ["x"]}]}}), "path \"a..b\" is not a valid path")]
#[case(json!({"id": "new:t", "kind": "router", "name": "T", "router": {"mode": "json", "routes": [{"name": "r", "condition": {"path": "a", "op": "exists"}, "to": ["ghost"]}]}}), "route sends to an unknown node: ghost")]
#[case(json!({"kind": "router", "id": "new:t", "name": "T", "router": {"mode": "json", "routes": [{"name": "r", "condition": {"path": "a", "op": "exists"}, "to": ["new:t"]}]}}), "a router cannot send to itself:")]
#[tokio::test]
async fn an_invalid_router_line_is_refused(#[case] line: Value, #[case] message: &str) {
    let app = seeded(Vec::new());
    let reply = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "R", "lines": [line]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert!(reply.error().starts_with(message), "{}", reply.error());
}

#[tokio::test]
async fn an_unknown_operator_is_a_bad_body() {
    let app = seeded(Vec::new());
    let line = json!({"kind": "router", "name": "T", "router": {"mode": "json", "routes": [
        {"name": "r", "condition": {"path": "a", "op": "like", "value": "x"}, "to": [LINE]}
    ]}});
    let reply = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "R", "lines": [line]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
}

fn with_form_entry(app: &TestApp, id: &str) {
    with_entry(app, id, fb_storage::EntryKind::Manual, LINE);
    let form = fb_storage::Form::new(vec![
        fb_storage::Field {
            key: "title".into(),
            label: "Title".into(),
            kind: fb_storage::FieldKind::Text,
            required: true,
            options: vec![],
        },
        fb_storage::Field {
            key: "kind".into(),
            label: "Kind".into(),
            kind: fb_storage::FieldKind::Choice,
            required: false,
            options: vec!["bug".into(), "idea".into()],
        },
        fb_storage::Field {
            key: "shot".into(),
            label: "Screenshot".into(),
            kind: fb_storage::FieldKind::Image,
            required: false,
            options: vec![],
        },
    ])
    .unwrap();
    app.work.lock().factories[0]
        .entries
        .last_mut()
        .unwrap()
        .form = Some(form);
}

#[tokio::test]
async fn a_form_entry_turns_a_submission_into_a_unit_a_json_journal_and_images() {
    let app = seeded(Vec::new());
    with_form_entry(&app, "e1");
    let reply = post(
        &app,
        &requests(FACTORY, "e1"),
        json!({"fields": {
            "title": "Cart returns 500",
            "kind": "bug",
            "shot": {"name": "cart.png", "type": "image/png", "data": "iVBORw0KGgo="}
        }}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.error());
    let unit = reply.json();
    assert_eq!(unit["title"], "Cart returns 500");
    assert_eq!(
        unit["request"],
        "Title: Cart returns 500\nKind: bug\nScreenshot: cart.png (image/png, 8 B)"
    );
    let id = unit["id"].as_str().unwrap();

    let records = get(&app, &format!("/api/v1/units/{id}/journal"))
        .await
        .json();
    let payload: Value = serde_json::from_str(records[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(payload["title"], "Cart returns 500");
    assert_eq!(payload["kind"], "bug");
    assert_eq!(payload["shot"]["name"], "cart.png");
    assert_eq!(payload["shot"]["size"], 8);

    let list = get(&app, &format!("/api/v1/units/{id}/attachments"))
        .await
        .json();
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["id"], payload["shot"]["attachment"]);
    assert_eq!(list[0]["media_type"], "image/png");
    assert_eq!(list[0]["size"], 8);

    let one = get(
        &app,
        &format!(
            "/api/v1/units/{id}/attachments/{}",
            list[0]["id"].as_str().unwrap()
        ),
    )
    .await;
    assert_eq!(one.status, StatusCode::OK);
    assert_eq!(one.body.as_ref(), [137, 80, 78, 71, 13, 10, 26, 10]);
}

#[rstest]
#[case(json!({}), "fields are required")]
#[case(json!({"text": "free text"}), "fields are required")]
#[case(json!({"fields": {}}), "Title is required")]
#[case(json!({"fields": {"title": "t", "other": 1}}), "unknown field: other")]
#[case(json!({"fields": {"title": "t", "kind": "joke"}}), "Kind must be one of the choices (got \"joke\")")]
#[case(json!({"fields": {"title": "t", "shot": {"name": "a.svg", "type": "image/svg+xml", "data": "AA=="}}}), "Screenshot: must be a png, jpeg, gif or webp image")]
#[tokio::test]
async fn a_bad_submission_is_refused_and_nothing_is_stored(
    #[case] body: Value,
    #[case] error: &str,
) {
    let app = seeded(Vec::new());
    with_form_entry(&app, "e1");
    let reply = post(&app, &requests(FACTORY, "e1"), body).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error(), error);
    let work = app.work.lock();
    assert!(work.units.is_empty() && work.records.is_empty() && work.attachments.is_empty());
}

#[tokio::test]
async fn an_entry_without_a_form_refuses_fields() {
    let app = seeded(Vec::new());
    with_entry(&app, "e1", fb_storage::EntryKind::Manual, LINE);
    let reply = post(&app, &requests(FACTORY, "e1"), json!({"fields": {"a": 1}})).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error(), "this entry has no form");
}

#[tokio::test]
async fn attachments_are_visible_with_their_unit_only() {
    let app = seeded(vec![on_workbench("bobs", "bob")]);
    for path in [
        "/api/v1/units/bobs/attachments",
        "/api/v1/units/bobs/attachments/x",
        "/api/v1/units/nope/attachments",
    ] {
        assert_eq!(
            get(&app, path).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    let mine = seeded(vec![in_factory("u1", FACTORY, UnitState::InProgress)]);
    assert_eq!(
        get(&mine, "/api/v1/units/u1/attachments").await.json(),
        json!([])
    );
    let missing = get(&mine, "/api/v1/units/u1/attachments/x").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.error(), "attachment not found");
}

#[tokio::test]
async fn a_form_is_stored_on_a_manual_entry_and_refused_on_another() {
    let app = seeded(Vec::new());
    let form = json!([
        {"key": "title", "label": "Title", "kind": "text", "required": true},
        {"key": "kind", "label": "Kind", "kind": "choice", "options": ["bug", "idea"]},
        {"key": "shot", "label": "Screenshot", "kind": "image"}
    ]);
    let created = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "entries": [
            {"kind": "manual", "name": "Team", "form": form}
        ]}),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.error());
    let entry = created.json()["entries"][0].clone();
    assert_eq!(
        entry["form"]["fields"][1]["options"],
        json!(["bug", "idea"])
    );
    assert_eq!(entry["form"]["fields"][0]["required"], true);

    for (kind, body, error) in [
        (
            "sentry",
            json!([{"key": "a", "label": "A", "kind": "text"}]),
            "only a manual entry has a form",
        ),
        (
            "manual",
            json!([{"key": "A", "label": "A", "kind": "text"}]),
            "field key must be lowercase",
        ),
        (
            "manual",
            json!([{"key": "a", "label": "A", "kind": "choice"}]),
            "field \"a\" needs choices",
        ),
    ] {
        let reply = post(
            &app,
            "/api/v1/factories",
            json!({"project_id": PROJECT, "name": "F", "entries": [{"kind": kind, "name": "E", "form": body}]}),
        )
        .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        assert!(reply.error().starts_with(error), "{}", reply.error());
    }
}

#[tokio::test]
async fn a_pull_request_exit_is_run_by_a_harness_and_a_model() {
    let app = seeded(Vec::new());
    let created = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "exits": [
            {"kind": "pull_request", "name": "Open PR", "harness": "gemini_cli", "model": "gemini-2.5-pro"},
            {"kind": "pull_request", "name": "Default PR"},
            {"kind": "merge", "name": "Merge"}
        ]}),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.error());
    let exits = created.json()["exits"].clone();
    assert_eq!(
        (exits[0]["harness"].as_str(), exits[0]["model"].as_str()),
        (Some("gemini_cli"), Some("gemini-2.5-pro"))
    );
    assert_eq!(
        (exits[1]["harness"].as_str(), exits[1]["model"].as_str()),
        (Some("claude_code"), Some(""))
    );
    assert_eq!(exits[2]["harness"], Value::Null);
}

#[rstest]
#[case(json!({"kind": "merge", "name": "M", "harness": "codex"}), "only a pull_request exit names a harness or a model")]
#[case(json!({"kind": "message", "name": "M", "model": "gpt-5"}), "only a pull_request exit names a harness or a model")]
#[case(json!({"kind": "pull_request", "name": "P", "harness": "vim"}), "harness must be claude_code, codex or gemini_cli")]
#[case(json!({"kind": "pull_request", "name": "P", "harness": "codex", "model": "claude-opus-5-5"}), "model \"claude-opus-5-5\" is not offered by codex")]
#[tokio::test]
async fn a_bad_exit_agent_is_refused(#[case] exit: Value, #[case] error: &str) {
    let app = seeded(Vec::new());
    let reply = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "exits": [exit]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert!(reply.error().starts_with(error), "{}", reply.error());
}

#[tokio::test]
async fn a_pull_request_exit_keeps_its_instruction_and_no_other_node_has_one() {
    let app = seeded(Vec::new());
    let created = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "exits": [
            {"kind": "pull_request", "name": "PR", "body": " Reject without tests "}
        ]}),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.error());
    assert_eq!(created.json()["exits"][0]["body"], "Reject without tests");

    for bad in [
        json!({"project_id": PROJECT, "name": "F", "exits": [{"kind": "merge", "name": "M", "body": "x"}]}),
        json!({"project_id": PROJECT, "name": "F", "entries": [{"kind": "manual", "name": "E", "body": "x"}]}),
    ] {
        let reply = post(&app, "/api/v1/factories", bad).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        assert_eq!(reply.error(), "only a pull_request exit has an instruction");
    }
}

#[tokio::test]
async fn an_entry_refuses_a_harness() {
    let app = seeded(Vec::new());
    let reply = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "entries": [{"kind": "manual", "name": "E", "harness": "codex"}]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        reply.error(),
        "only a pull_request exit names a harness or a model"
    );
}

#[tokio::test]
async fn an_entry_and_an_exit_can_be_disconnected_and_a_disconnected_entry_receives_nothing() {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![automation(LINE, "Review")];
    let created = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "lines": [LINE], "entries": [
            {"kind": "manual", "name": "Loose", "detached": true},
            {"kind": "manual", "name": "Fed"}
        ], "exits": [{"kind": "merge", "name": "Loose", "detached": true}]}),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.error());
    let body = created.json();
    assert_eq!(body["entries"][0]["detached"], true);
    assert_eq!(body["entries"][1]["detached"], false);
    assert_eq!(body["exits"][0]["detached"], true);
    let id = body["id"].as_str().unwrap();
    let loose_id = body["entries"][0]["id"].as_str().unwrap();
    let fed_id = body["entries"][1]["id"].as_str().unwrap();

    let loose = post(&app, &requests(id, loose_id), json!({"text": "hello"})).await;
    assert_eq!(loose.status, StatusCode::CONFLICT);
    assert_eq!(loose.error(), "entry is not connected to a line");
    assert_eq!(
        post(&app, &requests(id, fed_id), json!({"text": "hello"}))
            .await
            .status,
        StatusCode::CREATED
    );
}

#[rstest]
#[case(
    "entries",
    "manual",
    "an entry cannot be disconnected and fed by a line"
)]
#[case("exits", "merge", "an exit cannot be disconnected and fed by a line")]
#[tokio::test]
async fn a_node_cannot_be_disconnected_and_fed(
    #[case] list: &str,
    #[case] kind: &str,
    #[case] error: &str,
) {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![automation(LINE, "Review")];
    let reply = post(
        &app,
        "/api/v1/factories",
        json!({"project_id": PROJECT, "name": "F", "lines": [LINE], list: [
            {"kind": kind, "name": "X", "line_id": LINE, "detached": true}
        ]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.error(), error);
}

fn linked_request(lines: Value) -> Value {
    json!({"project_id": PROJECT, "name": "Linked", "lines": lines})
}

#[tokio::test]
async fn the_links_of_a_line_are_stored_and_read_back() {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![
        automation("a1", "One"),
        automation("a2", "Two"),
        automation("a3", "Three"),
    ];
    let created = post(
        &app,
        "/api/v1/factories",
        linked_request(
            json!([{"id": "a1", "next": ["a2", "a3"]}, {"id": "a2", "next": ["a3"]}, "a3"]),
        ),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.error());
    let body = created.json();
    assert_eq!(body["lines"][0]["next"], json!(["a2", "a3"]));
    assert_eq!(body["lines"][1]["next"], json!(["a3"]));
    assert_eq!(body["lines"][2]["next"], json!([]));
    let id = body["id"].as_str().unwrap();
    let read = get(&app, &format!("/api/v1/factories/{id}")).await;
    assert_eq!(read.json(), body);
    let revised = put(
        &app,
        &format!("/api/v1/factories/{id}"),
        json!({"name": "Linked", "lines": ["a1", {"id": "a2", "next": ["a1"]}, "a3"]}),
    )
    .await;
    assert_eq!(revised.status, StatusCode::OK, "{}", revised.error());
    assert_eq!(revised.json()["lines"][0]["next"], json!([]));
    assert_eq!(revised.json()["lines"][1]["next"], json!(["a1"]));
}

#[rstest]
#[case(json!([{"id": "a1", "next": ["ghost"]}, "a2"]), "line links to an unknown line: ghost")]
#[case(json!([{"id": "a1", "next": ["a1"]}, "a2"]), "line links to itself: a1")]
#[case(json!([{"id": "a1", "next": ["a2", "a2"]}, "a2"]), "line links twice: a2")]
#[case(json!([{"id": "a1", "next": ["a2"]}, {"id": "a2", "next": ["a1"]}]), "links make a cycle: a1")]
#[case(json!([{"id": "new:r", "kind": "router", "name": "R", "next": ["a1"], "router": {"mode": "json", "routes": [], "otherwise": ["a1"]}}, "a1"]), "a router leads by its routes: ")]
#[tokio::test]
async fn links_that_break_a_rule_are_refused_before_anything_is_stored(
    #[case] lines: Value,
    #[case] error: &str,
) {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![automation("a1", "One"), automation("a2", "Two")];
    let before = app.work.lock().factories.clone();
    let created = post(&app, "/api/v1/factories", linked_request(lines.clone())).await;
    assert_eq!(created.status, StatusCode::BAD_REQUEST);
    assert!(created.error().starts_with(error), "{}", created.error());
    let revised = put(
        &app,
        &format!("/api/v1/factories/{FACTORY}"),
        json!({"name": "Linked", "lines": lines}),
    )
    .await;
    assert_eq!(revised.status, StatusCode::BAD_REQUEST);
    assert!(revised.error().starts_with(error), "{}", revised.error());
    assert_eq!(app.work.lock().factories, before);
}

#[tokio::test]
async fn a_link_to_a_new_line_follows_the_id_the_server_gives() {
    let app = seeded(Vec::new());
    app.store.lock().automations = vec![automation("a1", "One")];
    let created = post(
        &app,
        "/api/v1/factories",
        linked_request(json!([
            {"id": "a1", "next": ["new:1", "new:2"]},
            {"id": "new:1", "kind": "script", "name": "Lint", "body": "make lint", "next": ["new:2"]},
            {"id": "new:2", "kind": "script", "name": "Fix", "body": "make fix"}
        ])),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.error());
    let lines = created.json()["lines"].clone();
    let lint = lines[1]["automation_id"].as_str().unwrap();
    let fix = lines[2]["automation_id"].as_str().unwrap();
    assert_ne!(lint, "new:1");
    assert_eq!(lines[0]["next"], json!([lint, fix]));
    assert_eq!(lines[1]["next"], json!([fix]));
    assert_eq!(lines[2]["next"], json!([]));
}

#[tokio::test]
async fn only_a_signed_in_person_changes_what_a_factory_runs() {
    let app = TestApp::new();
    for (method, path) in [
        (Method::POST, "/api/v1/factories"),
        (Method::PUT, "/api/v1/factories/f1"),
        (Method::DELETE, "/api/v1/factories/f1"),
        (Method::POST, "/api/v1/units/u1/send"),
        (Method::POST, "/api/v1/factories/f1/entries/e1/requests"),
        (Method::PUT, "/api/v1/factories/f1/lines/l1/skills"),
        (Method::POST, "/api/v1/units"),
        (Method::PUT, "/api/v1/units/u1"),
        (Method::DELETE, "/api/v1/units/u1"),
        (Method::POST, "/api/v1/units/u1/take"),
        (Method::POST, "/api/v1/units/u1/relaunch"),
        (Method::POST, "/api/v1/units/u1/cancel"),
        (Method::POST, "/api/v1/units/u1/pause"),
        (Method::POST, "/api/v1/units/u1/resume"),
        (Method::POST, "/api/v1/units/u1/runs/r1/replay"),
        (Method::POST, "/api/v1/units/u1/continue"),
        (Method::POST, "/api/v1/units/u1/reject"),
        (Method::POST, "/api/v1/units/u1/session"),
        (Method::DELETE, "/api/v1/units/u1/session"),
        (Method::POST, "/api/v1/units/u1/session/terminals"),
        (Method::DELETE, "/api/v1/units/u1/session/terminals/t1"),
        (Method::PUT, "/api/v1/units/u1/skills"),
        (Method::POST, "/api/v1/skills"),
        (Method::PUT, "/api/v1/skills/s1"),
        (Method::DELETE, "/api/v1/skills/s1"),
        (Method::POST, "/api/v1/skills/s1/share"),
        (Method::POST, "/api/v1/skills/s1/unshare"),
    ] {
        let reply = app.request(method.clone(), path, None, Some("{}")).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }
}

#[tokio::test]
async fn the_runs_of_a_unit_on_someone_elses_workbench_are_not_found() {
    let app = TestApp::new();
    app.work.lock().units = vec![on_workbench("u9", "someone-else")];
    let reply = get(&app, "/api/v1/units/u9/runs").await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn only_a_stalled_unit_of_a_factory_is_relaunched() {
    let app = TestApp::new();
    let mut stalled = on_workbench("u9", "");
    stalled.place = Place::Factory;
    stalled.state = Some(UnitState::Stalled);
    app.work.lock().units = vec![stalled];
    let reply = call(&app, Method::POST, "/api/v1/units/u9/relaunch", None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(reply.json()["state"], "in_progress");
    let again = call(&app, Method::POST, "/api/v1/units/u9/relaunch", None).await;
    assert_eq!(again.status, StatusCode::CONFLICT);
}

#[rstest::rstest]
#[case("/api/v1/units/running/pause", StatusCode::OK)]
#[case("/api/v1/units/running/resume", StatusCode::OK)]
#[case("/api/v1/units/idle/pause", StatusCode::CONFLICT)]
#[case("/api/v1/units/running/cancel", StatusCode::OK)]
#[case("/api/v1/units/idle/cancel", StatusCode::CONFLICT)]
#[case("/api/v1/units/nope/pause", StatusCode::NOT_FOUND)]
#[case("/api/v1/units/nope/resume", StatusCode::NOT_FOUND)]
#[case("/api/v1/units/nope/cancel", StatusCode::NOT_FOUND)]
#[tokio::test]
async fn a_run_is_paused_resumed_and_cancelled(#[case] path: &str, #[case] status: StatusCode) {
    let app = TestApp::new();
    let mut running = on_workbench("running", "");
    running.place = Place::Factory;
    running.state = Some(UnitState::InProgress);
    let mut idle = on_workbench("idle", "");
    idle.place = Place::Factory;
    idle.state = Some(UnitState::Waiting);
    app.work.lock().units = vec![running, idle];
    let reply = call(&app, Method::POST, path, None).await;
    assert_eq!(reply.status, status, "{}", reply.text());
}
