use std::sync::atomic::Ordering;

use axum::http::{Method, StatusCode};
use chrono::Utc;
use fb_storage::{Factory, Line, Place, Project, Scope, Skill, Unit};
use rstest::rstest;
use serde_json::{Value, json};

use super::fakes::{Reply, TestApp};

const ME: &str = "authenticated-user";
const BEARER: &str = "Bearer anything";
const PROJECT: &str = "p1";
const FACTORY: &str = "f1";
const LINE: &str = "a1";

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

async fn delete(app: &TestApp, path: &str) -> Reply {
    call(app, Method::DELETE, path, None).await
}

fn skill(id: &str, name: &str, scope: Scope, owner: &str) -> Skill {
    let now = Utc::now();
    Skill {
        id: id.to_owned(),
        project_id: PROJECT.to_owned(),
        name: name.to_owned(),
        description: format!("when to use {name}"),
        instructions: format!("how to {name}"),
        scope,
        owner: owner.to_owned(),
        created_by: owner.to_owned(),
        created_at: now,
        updated_at: now,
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

fn factory() -> Factory {
    let now = Utc::now();
    Factory {
        id: FACTORY.to_owned(),
        project_id: PROJECT.to_owned(),
        name: "Product".to_owned(),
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

fn unit(id: &str, holder: &str) -> Unit {
    let now = Utc::now();
    Unit {
        id: id.to_owned(),
        project_id: PROJECT.to_owned(),
        title: "Fix".to_owned(),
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

fn seeded(skills: Vec<Skill>) -> TestApp {
    let app = TestApp::new();
    {
        let mut work = app.work.lock();
        work.projects = vec![project(PROJECT)];
        work.factories.push(factory());
        work.skills = skills;
    }
    app
}

fn names(reply: &Reply) -> Vec<String> {
    reply
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn a_skill_is_personal_unless_it_says_otherwise() {
    let app = seeded(Vec::new());
    let reply = post(
        &app,
        "/api/v1/skills",
        json!({"project_id": PROJECT, "name": "pr-review", "description": " Review a change ", "instructions": "1. Read"}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let created = reply.json();
    assert_eq!(created["name"], "pr-review");
    assert_eq!(created["description"], "Review a change");
    assert_eq!(created["instructions"], "1. Read");
    assert_eq!(created["scope"], "personal");
    assert_eq!(created["owner"], ME);
    assert_eq!(created["created_by"], ME);
    assert!(!created["id"].as_str().unwrap().is_empty());
}

#[tokio::test]
async fn a_project_skill_has_no_owner() {
    let app = seeded(Vec::new());
    let reply = post(
        &app,
        "/api/v1/skills",
        json!({"project_id": PROJECT, "name": "pr-review", "description": "d", "instructions": "i", "scope": "project"}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    assert_eq!(reply.json()["scope"], "project");
    assert_eq!(reply.json()["owner"], "");
}

#[rstest]
#[case(json!({"project_id": PROJECT, "name": "Bad Name", "description": "d", "instructions": "i"}), "invalid skill name")]
#[case(json!({"project_id": PROJECT, "name": "", "description": "d", "instructions": "i"}), "invalid skill name")]
#[case(json!({"project_id": PROJECT, "name": "ok", "description": "  ", "instructions": "i"}), "description is required")]
#[case(json!({"project_id": PROJECT, "name": "ok", "description": "d", "instructions": ""}), "instructions are required")]
#[case(json!({"project_id": PROJECT, "name": "ok", "description": "d", "instructions": "i", "scope": "everyone"}), "scope must be personal or project")]
#[case(json!({"name": "ok", "description": "d", "instructions": "i"}), "project_id is required")]
#[tokio::test]
async fn a_skill_that_breaks_a_rule_is_refused(#[case] body: Value, #[case] message: &str) {
    let app = seeded(Vec::new());
    let reply = post(&app, "/api/v1/skills", body).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert!(
        reply.json()["error"].as_str().unwrap().contains(message),
        "{}",
        reply.json()
    );
    assert!(app.work.lock().skills.is_empty());
}

#[tokio::test]
async fn a_body_that_is_not_json_is_refused() {
    let app = seeded(Vec::new());
    let reply = app
        .request(Method::POST, "/api/v1/skills", Some(BEARER), Some("{"))
        .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert!(
        reply.json()["error"]
            .as_str()
            .unwrap()
            .starts_with("invalid request body: ")
    );
}

#[tokio::test]
async fn a_skill_of_an_unknown_project_is_not_found() {
    let app = seeded(Vec::new());
    let reply = post(
        &app,
        "/api/v1/skills",
        json!({"project_id": "nope", "name": "ok", "description": "d", "instructions": "i"}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_name_cannot_be_used_twice() {
    let app = seeded(vec![skill("s1", "review", Scope::Project, "")]);
    for scope in ["project", "personal"] {
        let reply = post(
            &app,
            "/api/v1/skills",
            json!({"project_id": PROJECT, "name": "review", "description": "d", "instructions": "i", "scope": scope}),
        )
        .await;
        assert_eq!(reply.status, StatusCode::CONFLICT, "{scope}");
        assert_eq!(reply.json()["error"], "skill name already used");
    }
}

#[tokio::test]
async fn a_list_holds_the_project_skills_and_the_callers_personal_ones() {
    let app = seeded(vec![
        skill("s1", "b-shared", Scope::Project, ""),
        skill("s2", "a-mine", Scope::Personal, ME),
        skill("s3", "c-theirs", Scope::Personal, "bob"),
    ]);
    let all = get(&app, &format!("/api/v1/skills?project_id={PROJECT}")).await;
    assert_eq!(all.status, StatusCode::OK);
    assert_eq!(names(&all), ["a-mine", "b-shared"]);
    assert!(all.json()[0].get("instructions").is_none());
    let mine = get(
        &app,
        &format!("/api/v1/skills?project_id={PROJECT}&scope=personal"),
    )
    .await;
    assert_eq!(names(&mine), ["a-mine"]);
    let shared = get(
        &app,
        &format!("/api/v1/skills?project_id={PROJECT}&scope=project"),
    )
    .await;
    assert_eq!(names(&shared), ["b-shared"]);
}

#[rstest]
#[case("/api/v1/skills", StatusCode::BAD_REQUEST)]
#[case("/api/v1/skills?project_id=nope", StatusCode::NOT_FOUND)]
#[case("/api/v1/skills?project_id=p1&scope=all", StatusCode::BAD_REQUEST)]
#[tokio::test]
async fn a_list_needs_a_known_project_and_scope(#[case] path: &str, #[case] status: StatusCode) {
    let app = seeded(Vec::new());
    assert_eq!(get(&app, path).await.status, status);
}

#[tokio::test]
async fn one_skill_comes_with_the_lines_that_carry_it() {
    let app = seeded(vec![skill("s1", "review", Scope::Project, "")]);
    let none = get(&app, "/api/v1/skills/s1").await;
    assert_eq!(none.status, StatusCode::OK);
    assert_eq!(none.json()["instructions"], "how to review");
    assert_eq!(none.json()["lines"], json!([]));
    put(
        &app,
        &format!("/api/v1/factories/{FACTORY}/lines/{LINE}/skills"),
        json!({"skills": ["s1"]}),
    )
    .await;
    let used = get(&app, "/api/v1/skills/s1").await;
    assert_eq!(
        used.json()["lines"],
        json!([{"factory_id": FACTORY, "factory_name": "Product", "automation_id": LINE, "line_name": "Review"}])
    );
}

#[rstest]
#[case(Method::GET, "/api/v1/skills/s1", None)]
#[case(Method::PUT, "/api/v1/skills/s1", Some(json!({"description": "x"})))]
#[case(Method::DELETE, "/api/v1/skills/s1", None)]
#[case(Method::POST, "/api/v1/skills/s1/share", None)]
#[case(Method::POST, "/api/v1/skills/s1/unshare", None)]
#[tokio::test]
async fn the_personal_skill_of_someone_else_is_not_found(
    #[case] method: Method,
    #[case] path: &str,
    #[case] body: Option<Value>,
) {
    let app = seeded(vec![skill("s1", "secret", Scope::Personal, "bob")]);
    let reply = call(&app, method, path, body).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.json()["error"], "skill not found");
    assert_eq!(app.work.lock().skills.len(), 1);
}

#[tokio::test]
async fn an_unknown_skill_is_not_found() {
    let app = seeded(Vec::new());
    assert_eq!(
        get(&app, "/api/v1/skills/nope").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn an_update_changes_only_the_fields_it_carries() {
    let app = seeded(vec![skill("s1", "review", Scope::Personal, ME)]);
    let reply = put(
        &app,
        "/api/v1/skills/s1",
        json!({"description": " new ", "name": null}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    let updated = reply.json();
    assert_eq!(updated["description"], "new");
    assert_eq!(updated["name"], "review");
    assert_eq!(updated["instructions"], "how to review");
}

#[rstest]
#[case(json!({"name": "Bad"}), StatusCode::BAD_REQUEST)]
#[case(json!({"description": " "}), StatusCode::BAD_REQUEST)]
#[case(json!({"instructions": ""}), StatusCode::BAD_REQUEST)]
#[case(json!({"name": "taken"}), StatusCode::CONFLICT)]
#[tokio::test]
async fn an_update_that_breaks_a_rule_changes_nothing(
    #[case] body: Value,
    #[case] status: StatusCode,
) {
    let app = seeded(vec![
        skill("s1", "review", Scope::Personal, ME),
        skill("s2", "taken", Scope::Project, ""),
    ]);
    let reply = put(&app, "/api/v1/skills/s1", body).await;
    assert_eq!(reply.status, status);
    assert_eq!(app.work.lock().skills[0].name, "review");
    assert_eq!(app.work.lock().skills[0].description, "when to use review");
}

#[tokio::test]
async fn the_body_of_an_update_is_checked_before_the_skill_is_looked_up() {
    let app = seeded(Vec::new());
    let reply = put(&app, "/api/v1/skills/nope", json!({"name": "Bad"})).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_skill_is_deleted_once() {
    let app = seeded(vec![skill("s1", "review", Scope::Personal, ME)]);
    let first = delete(&app, "/api/v1/skills/s1").await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(first.json(), json!({"status": "deleted"}));
    assert_eq!(
        delete(&app, "/api/v1/skills/s1").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn sharing_then_unsharing_moves_a_skill_between_scopes() {
    let app = seeded(vec![skill("s1", "review", Scope::Personal, ME)]);
    let shared = post(&app, "/api/v1/skills/s1/share", json!({})).await;
    assert_eq!(shared.status, StatusCode::OK);
    assert_eq!(shared.json()["scope"], "project");
    assert_eq!(shared.json()["owner"], "");
    let again = post(&app, "/api/v1/skills/s1/share", json!({})).await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    assert_eq!(again.json()["error"], "skill is already shared");
    let unshared = post(&app, "/api/v1/skills/s1/unshare", json!({})).await;
    assert_eq!(unshared.status, StatusCode::OK);
    assert_eq!(unshared.json()["scope"], "personal");
    assert_eq!(unshared.json()["owner"], ME);
    let twice = post(&app, "/api/v1/skills/s1/unshare", json!({})).await;
    assert_eq!(twice.status, StatusCode::CONFLICT);
    assert_eq!(twice.json()["error"], "skill is not shared");
}

#[tokio::test]
async fn sharing_a_name_a_project_skill_has_is_refused() {
    let app = seeded(vec![
        skill("s1", "review", Scope::Project, ""),
        skill("s2", "review", Scope::Personal, ME),
    ]);
    let reply = post(&app, "/api/v1/skills/s2/share", json!({})).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.json()["error"], "skill name already used");
}

#[tokio::test]
async fn unsharing_takes_the_skill_off_the_lines() {
    let app = seeded(vec![skill("s1", "review", Scope::Project, "")]);
    put(
        &app,
        &format!("/api/v1/factories/{FACTORY}/lines/{LINE}/skills"),
        json!({"skills": ["s1"]}),
    )
    .await;
    post(&app, "/api/v1/skills/s1/unshare", json!({})).await;
    let factory = get(&app, &format!("/api/v1/factories/{FACTORY}")).await;
    assert_eq!(factory.json()["lines"][0]["skills"], json!([]));
}

#[tokio::test]
async fn a_line_carries_the_skills_it_is_given_in_order() {
    let app = seeded(vec![
        skill("s1", "alpha", Scope::Project, ""),
        skill("s2", "beta", Scope::Project, ""),
    ]);
    let reply = put(
        &app,
        &format!("/api/v1/factories/{FACTORY}/lines/{LINE}/skills"),
        json!({"skills": ["s2", "s1"]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    let skills = reply.json()["lines"][0]["skills"].clone();
    assert_eq!(
        skills,
        json!([
            {"id": "s2", "name": "beta", "description": "when to use beta"},
            {"id": "s1", "name": "alpha", "description": "when to use alpha"},
        ])
    );
    let read = get(&app, &format!("/api/v1/factories/{FACTORY}")).await;
    assert_eq!(read.json()["lines"][0]["skills"], skills);
    let cleared = put(
        &app,
        &format!("/api/v1/factories/{FACTORY}/lines/{LINE}/skills"),
        json!({"skills": []}),
    )
    .await;
    assert_eq!(cleared.json()["lines"][0]["skills"], json!([]));
}

#[rstest]
#[case(json!({"skills": ["s1", "s1"]}), "skill listed twice: s1")]
#[case(json!({"skills": ["nope"]}), "unknown skill: nope")]
#[case(json!({"skills": ["s3"]}), "unknown skill: s3")]
#[case(json!({"skills": ["s2"]}), "skill is personal: mine")]
#[tokio::test]
async fn a_line_refuses_what_it_cannot_carry(#[case] body: Value, #[case] message: &str) {
    let app = seeded(vec![
        skill("s1", "shared", Scope::Project, ""),
        skill("s2", "mine", Scope::Personal, ME),
        skill("s3", "theirs", Scope::Personal, "bob"),
    ]);
    let reply = put(
        &app,
        &format!("/api/v1/factories/{FACTORY}/lines/{LINE}/skills"),
        body,
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.json()["error"], message);
    assert!(app.work.lock().factories[0].lines[0].skills.is_empty());
}

#[rstest]
#[case("nope", LINE)]
#[case(FACTORY, "nope")]
#[tokio::test]
async fn a_skill_goes_on_a_line_that_exists(#[case] factory: &str, #[case] line: &str) {
    let app = seeded(vec![skill("s1", "shared", Scope::Project, "")]);
    let reply = put(
        &app,
        &format!("/api/v1/factories/{factory}/lines/{line}/skills"),
        json!({"skills": ["s1"]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_worker_lists_every_skill_it_can_load_with_its_switch() {
    let app = seeded(vec![
        skill("s1", "shared", Scope::Project, ""),
        skill("s2", "mine", Scope::Personal, ME),
        skill("s3", "theirs", Scope::Personal, "bob"),
    ]);
    app.work.lock().units.push(unit("u1", ME));
    let before = get(&app, "/api/v1/units/u1/skills").await;
    assert_eq!(before.status, StatusCode::OK);
    assert_eq!(
        before.json(),
        json!([
            {"id": "s2", "name": "mine", "description": "when to use mine", "scope": "personal", "enabled": true},
            {"id": "s1", "name": "shared", "description": "when to use shared", "scope": "project", "enabled": true},
        ])
    );
    let after = put(&app, "/api/v1/units/u1/skills", json!({"disabled": ["s2"]})).await;
    assert_eq!(after.status, StatusCode::OK);
    let enabled: Vec<(String, bool)> = after
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["id"].as_str().unwrap().to_owned(),
                s["enabled"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(enabled, [("s2".to_owned(), false), ("s1".to_owned(), true)]);
    assert_eq!(app.work.lock().disabled["u1"], ["s2"]);
    let cleared = put(&app, "/api/v1/units/u1/skills", json!({"disabled": []})).await;
    assert!(
        cleared
            .json()
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["enabled"] == true)
    );
}

#[rstest]
#[case(json!({"disabled": ["nope"]}), "unknown skill: nope")]
#[case(json!({"disabled": ["s3"]}), "unknown skill: s3")]
#[tokio::test]
async fn a_worker_switches_off_only_skills_it_can_load(#[case] body: Value, #[case] message: &str) {
    let app = seeded(vec![skill("s3", "theirs", Scope::Personal, "bob")]);
    app.work.lock().units.push(unit("u1", ME));
    let reply = put(&app, "/api/v1/units/u1/skills", body).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.json()["error"], message);
    assert!(app.work.lock().disabled.is_empty());
}

#[rstest]
#[case(Method::GET)]
#[case(Method::PUT)]
#[tokio::test]
async fn the_worker_of_someone_else_is_not_found(#[case] method: Method) {
    let app = seeded(vec![skill("s1", "shared", Scope::Project, "")]);
    app.work.lock().units.push(unit("u1", "bob"));
    let body = (method == Method::PUT).then(|| json!({"disabled": []}));
    let reply = call(&app, method, "/api/v1/units/u1/skills", body).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    let unknown = get(&app, "/api/v1/units/nope/skills").await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
}

#[rstest]
#[case(Method::GET, "/api/v1/skills?project_id=p1", None)]
#[case(Method::POST, "/api/v1/skills", Some(json!({"project_id": "p1", "name": "ok", "description": "d", "instructions": "i"})))]
#[case(Method::GET, "/api/v1/skills/s1", None)]
#[case(Method::DELETE, "/api/v1/skills/s1", None)]
#[case(Method::POST, "/api/v1/skills/s1/share", None)]
#[tokio::test]
async fn a_store_failure_is_an_internal_error(
    #[case] method: Method,
    #[case] path: &str,
    #[case] body: Option<Value>,
) {
    let app = seeded(vec![skill("s1", "review", Scope::Personal, ME)]);
    app.work.fail.store(true, Ordering::SeqCst);
    let reply = call(&app, method, path, body).await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
}
