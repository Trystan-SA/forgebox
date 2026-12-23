#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{DateTime, SubsecRound, Utc};
use fb_sdk::{AutomationRecord, AutomationStore};
use fb_storage::workbench::{Change, Deletion, Outcome, Session, Start, Store};
use fb_storage::{
    Addition, Factory, FactoryStore, Line, MIGRATIONS, Move, PgStore, Place, Project, ProjectStore,
    Unit, UnitStore,
};
use fb_workbench::{Agent, State, Step};
use sqlx::Executor;
use uuid::Uuid;

fn dsn() -> String {
    std::env::var("FORGEBOX_TEST_DATABASE_URL")
        .expect("FORGEBOX_TEST_DATABASE_URL must point at a PostgreSQL with pgvector")
}

async fn store() -> PgStore {
    PgStore::connect(&dsn()).await.expect("connect and migrate")
}

fn id(prefix: &str) -> String {
    format!("{prefix}-{}", Uuid::new_v4())
}

fn now() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(6)
}

async fn project(s: &PgStore) -> Project {
    let project_id = id("project");
    let project = Project {
        name: "shop".into(),
        repository: format!("https://git.example.com/acme/{project_id}.git"),
        id: project_id,
        created_by: "ana".into(),
        created_at: now(),
        updated_at: now(),
    };
    assert_eq!(s.create_project(&project).await.unwrap(), Addition::Added);
    project
}

async fn opened(s: &PgStore, holder: &str) -> Unit {
    let project_id = project(s).await.id;
    opened_in(s, &project_id, holder).await
}

async fn opened_in(s: &PgStore, project_id: &str, holder: &str) -> Unit {
    let unit = Unit {
        id: id("unit"),
        project_id: project_id.to_owned(),
        title: "Empty cart returns 500".into(),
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
        created_at: now(),
        updated_at: now(),
    };
    s.create_unit(&unit).await.unwrap();
    unit
}

fn session(unit: &Unit, user: &str) -> Session {
    Session::starting(&id("session"), &unit.id, Agent::Copilot, user, now())
}

async fn started(s: &PgStore, unit: &Unit, user: &str) -> Session {
    match s.start_session(&session(unit, user)).await.unwrap() {
        Start::Started(session) => session,
        other => panic!("not started: {other:?}"),
    }
}

fn done(outcome: Outcome) -> Session {
    match outcome {
        Outcome::Done(session) => session,
        other => panic!("not done: {other:?}"),
    }
}

#[tokio::test]
async fn start_round_trips_a_session_in_boot() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let new = session(&unit, "ana");
    let got = match s.start_session(&new).await.unwrap() {
        Start::Started(session) => session,
        other => panic!("{other:?}"),
    };
    assert_eq!(got, new);
    assert_eq!(s.get_session(&new.id).await.unwrap(), Some(new.clone()));
    assert_eq!(s.session_of_unit(&unit.id).await.unwrap(), Some(new));
    assert_eq!(s.get_session("nope").await.unwrap(), None);
    assert_eq!(s.session_of_unit("nope").await.unwrap(), None);
}

#[tokio::test]
async fn start_is_refused_off_the_callers_workbench() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    assert_eq!(
        s.start_session(&session(&unit, "bob")).await.unwrap(),
        Start::NotOnWorkbench
    );
    let mut unknown = session(&unit, "ana");
    unknown.unit_id = id("no-unit");
    assert_eq!(
        s.start_session(&unknown).await.unwrap(),
        Start::NotOnWorkbench
    );
    assert_eq!(s.session_of_unit(&unit.id).await.unwrap(), None);
}

#[tokio::test]
async fn a_factory_unit_is_previewed_not_worked_on_and_taking_it_ends_the_preview() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let preview = Session::previewing(&id("session"), &unit.id, "ana", now());
    assert_eq!(
        s.start_session(&preview).await.unwrap(),
        Start::NotOnWorkbench
    );
    sqlx::query(
        "UPDATE units_of_work SET place = 'factory', holder = '', state = 'waiting' WHERE id = $1",
    )
    .bind(&unit.id)
    .execute(s.pool())
    .await
    .unwrap();
    assert_eq!(
        s.start_session(&session(&unit, "ana")).await.unwrap(),
        Start::NotOnWorkbench
    );
    assert_eq!(
        s.start_session(&preview).await.unwrap(),
        Start::Started(preview.clone())
    );
    assert_eq!(
        s.get_session(&preview.id).await.unwrap(),
        Some(preview.clone())
    );

    s.take_unit(&unit.id, "ana").await.unwrap();

    let ended = s.get_session(&preview.id).await.unwrap().unwrap();
    assert_eq!(ended.state, State::Stopped);
}

#[tokio::test]
async fn a_second_start_returns_the_active_session() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let first = started(&s, &unit, "ana").await;
    let again = s.start_session(&session(&unit, "ana")).await.unwrap();
    assert_eq!(again, Start::Active(first.clone()));
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM workbench_sessions WHERE unit_id = $1")
            .bind(&unit.id)
            .fetch_one(s.pool())
            .await
            .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn concurrent_starts_have_one_winner() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let s = s.clone();
        let new = session(&unit, "ana");
        tasks.push(tokio::spawn(
            async move { s.start_session(&new).await.unwrap() },
        ));
    }
    let mut winners = 0;
    for task in tasks {
        if matches!(task.await.unwrap(), Start::Started(_)) {
            winners += 1;
        }
    }
    assert_eq!(winners, 1);
}

#[tokio::test]
async fn a_new_session_can_start_once_the_last_one_ended() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let first = started(&s, &unit, "ana").await;
    done(
        s.end_session(
            &first.id,
            State::Failed,
            Some(Step::Install),
            "npm ci failed",
        )
        .await
        .unwrap(),
    );
    let second = started(&s, &unit, "ana").await;
    assert_ne!(second.id, first.id);
    assert_eq!(s.session_of_unit(&unit.id).await.unwrap(), Some(second));
}

#[tokio::test]
async fn the_last_session_is_returned_when_none_is_active() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let first = started(&s, &unit, "ana").await;
    done(
        s.end_session(&first.id, State::Stopped, None, "")
            .await
            .unwrap(),
    );
    let second = started(&s, &unit, "ana").await;
    let ended = done(
        s.end_session(&second.id, State::Failed, Some(Step::Boot), "no image")
            .await
            .unwrap(),
    );
    assert_eq!(s.session_of_unit(&unit.id).await.unwrap(), Some(ended));
}

#[tokio::test]
async fn advance_moves_a_session_and_keeps_what_it_is_not_given() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let first = started(&s, &unit, "ana").await;

    let mut change = Change::to(State::Cloning);
    change.sandbox_id = Some("box-1".into());
    let cloning = done(
        s.advance_session(&first.id, State::Starting, &change)
            .await
            .unwrap(),
    );
    assert_eq!(cloning.state, State::Cloning);
    assert_eq!(cloning.step, Some(Step::Clone));
    assert_eq!(cloning.sandbox_id, "box-1");
    assert!(cloning.updated_at >= first.updated_at);

    let mut change = Change::to(State::Installing);
    change.preview_port = Some(3000);
    let installing = done(
        s.advance_session(&first.id, State::Cloning, &change)
            .await
            .unwrap(),
    );
    assert_eq!(installing.sandbox_id, "box-1");
    assert_eq!(installing.preview_port, Some(3000));

    done(
        s.advance_session(&first.id, State::Installing, &Change::to(State::Launching))
            .await
            .unwrap(),
    );
    let ready = done(
        s.advance_session(&first.id, State::Launching, &Change::to(State::Ready))
            .await
            .unwrap(),
    );
    assert_eq!(ready.step, None);
    assert_eq!(ready.sandbox_id, "box-1");
    assert_eq!(ready.preview_port, Some(3000));
    assert_eq!(s.get_session(&first.id).await.unwrap(), Some(ready));
}

#[tokio::test]
async fn advance_from_a_state_the_session_left_changes_nothing() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let first = started(&s, &unit, "ana").await;
    let stopped = done(
        s.end_session(&first.id, State::Stopped, None, "")
            .await
            .unwrap(),
    );
    let late = s
        .advance_session(&first.id, State::Starting, &Change::to(State::Cloning))
        .await
        .unwrap();
    assert_eq!(late, Outcome::Refused(stopped.clone()));
    assert_eq!(s.get_session(&first.id).await.unwrap(), Some(stopped));
    assert_eq!(
        s.advance_session("nope", State::Starting, &Change::to(State::Cloning))
            .await
            .unwrap(),
        Outcome::Missing
    );
}

#[tokio::test]
async fn end_sets_the_end_and_keeps_the_sandbox_until_it_is_released() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let first = started(&s, &unit, "ana").await;
    let mut change = Change::to(State::Cloning);
    change.sandbox_id = Some("box-2".into());
    done(
        s.advance_session(&first.id, State::Starting, &change)
            .await
            .unwrap(),
    );

    let failed = done(
        s.end_session(
            &first.id,
            State::Failed,
            Some(Step::Clone),
            "fatal: repository not found",
        )
        .await
        .unwrap(),
    );
    assert_eq!(failed.state, State::Failed);
    assert_eq!(failed.step, Some(Step::Clone));
    assert_eq!(failed.reason, "fatal: repository not found");
    assert_eq!(failed.sandbox_id, "box-2");
    assert!(failed.ended_at.is_some());

    let again = s
        .end_session(&first.id, State::Stopped, None, "")
        .await
        .unwrap();
    assert_eq!(again, Outcome::Refused(failed.clone()));
    assert_eq!(
        s.end_session("nope", State::Stopped, None, "")
            .await
            .unwrap(),
        Outcome::Missing
    );
}

#[tokio::test]
async fn end_to_an_active_state_is_an_error() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let first = started(&s, &unit, "ana").await;
    assert!(
        s.end_session(&first.id, State::Ready, None, "")
            .await
            .is_err()
    );
    assert_eq!(
        s.get_session(&first.id).await.unwrap().unwrap().state,
        State::Starting
    );
}

#[tokio::test]
async fn release_empties_the_sandbox_of_an_ended_session_only() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let first = started(&s, &unit, "ana").await;
    let mut change = Change::to(State::Cloning);
    change.sandbox_id = Some("box-3".into());
    done(
        s.advance_session(&first.id, State::Starting, &change)
            .await
            .unwrap(),
    );

    let active = s.release_sandbox(&first.id).await.unwrap();
    assert!(matches!(active, Outcome::Refused(ref current) if current.sandbox_id == "box-3"));

    done(
        s.end_session(&first.id, State::Stopped, None, "")
            .await
            .unwrap(),
    );
    let released = done(s.release_sandbox(&first.id).await.unwrap());
    assert_eq!(released.sandbox_id, "");
    assert_eq!(s.release_sandbox("nope").await.unwrap(), Outcome::Missing);
}

#[tokio::test]
async fn sessions_to_destroy_are_the_ended_ones_that_still_hold_a_sandbox() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let first = started(&s, &unit, "ana").await;
    let mut change = Change::to(State::Cloning);
    change.sandbox_id = Some("box-4".into());
    done(
        s.advance_session(&first.id, State::Starting, &change)
            .await
            .unwrap(),
    );

    let listed = |sessions: Vec<Session>| sessions.iter().any(|session| session.id == first.id);
    assert!(!listed(s.sessions_to_destroy().await.unwrap()));
    done(
        s.end_session(&first.id, State::Stopped, None, "")
            .await
            .unwrap(),
    );
    assert!(listed(s.sessions_to_destroy().await.unwrap()));
    done(s.release_sandbox(&first.id).await.unwrap());
    assert!(!listed(s.sessions_to_destroy().await.unwrap()));
}

#[tokio::test]
async fn ready_sessions_are_the_ready_ones_that_hold_a_sandbox() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let first = started(&s, &unit, "ana").await;
    let listed = |sessions: Vec<Session>| sessions.iter().any(|session| session.id == first.id);

    let mut change = Change::to(State::Cloning);
    change.sandbox_id = Some("box-5".into());
    done(
        s.advance_session(&first.id, State::Starting, &change)
            .await
            .unwrap(),
    );
    for (from, to) in [
        (State::Cloning, State::Installing),
        (State::Installing, State::Launching),
    ] {
        done(
            s.advance_session(&first.id, from, &Change::to(to))
                .await
                .unwrap(),
        );
        assert!(!listed(s.ready_sessions().await.unwrap()));
    }
    done(
        s.advance_session(&first.id, State::Launching, &Change::to(State::Ready))
            .await
            .unwrap(),
    );
    let ready = s.ready_sessions().await.unwrap();
    assert_eq!(
        ready
            .iter()
            .find(|session| session.id == first.id)
            .map(|session| session.sandbox_id.as_str()),
        Some("box-5")
    );

    done(
        s.end_session(
            &first.id,
            State::Failed,
            None,
            "the sandbox stopped: start the worker again",
        )
        .await
        .unwrap(),
    );
    assert!(!listed(s.ready_sessions().await.unwrap()));
}

async fn factory_for(s: &PgStore, project_id: &str) -> Factory {
    let automation_id = id("auto");
    s.create_automation(&AutomationRecord {
        id: automation_id.clone(),
        name: "Review".to_owned(),
        created_by: "ana".into(),
        sharing: "personal".into(),
        trigger: "{}".into(),
        nodes: "[]".into(),
        edges: "[]".into(),
        enabled: true,
        created_at: now(),
        updated_at: now(),
        ..AutomationRecord::default()
    })
    .await
    .unwrap();
    let factory = Factory {
        id: id("factory"),
        project_id: project_id.to_owned(),
        name: "Product factory".into(),
        entries: vec![],
        exits: Vec::new(),
        lines: vec![Line {
            at: None,
            kind: fb_storage::LineKind::Workflow,
            body: String::new(),
            harness: None,
            model: String::new(),
            router: None,
            automation_id,
            name: "Review".into(),
            skills: vec![],
            next: Vec::new(),
        }],
        created_by: "ana".into(),
        created_at: now(),
        updated_at: now(),
    };
    s.create_factory(&factory).await.unwrap();
    factory
}

#[tokio::test]
async fn sending_a_unit_stops_its_session_in_the_same_statement() {
    let s = store().await;
    let project_id = project(&s).await.id;
    let factory = factory_for(&s, &project_id).await;
    let unit = opened_in(&s, &project_id, "ana").await;
    let running = started(&s, &unit, "ana").await;
    let mut change = Change::to(State::Cloning);
    change.sandbox_id = Some("box-5".into());
    done(
        s.advance_session(&running.id, State::Starting, &change)
            .await
            .unwrap(),
    );

    let line = &factory.lines[0].automation_id;
    assert!(matches!(
        s.send_unit(&unit.id, "ana", &factory.id, line)
            .await
            .unwrap(),
        Move::Moved(_)
    ));

    let ended = s.get_session(&running.id).await.unwrap().unwrap();
    assert_eq!(ended.state, State::Stopped);
    assert_eq!(ended.step, None);
    assert!(ended.ended_at.is_some());
    assert_eq!(ended.sandbox_id, "box-5");
    assert!(
        s.sessions_to_destroy()
            .await
            .unwrap()
            .iter()
            .any(|session| session.id == running.id)
    );
}

#[tokio::test]
async fn a_refused_send_leaves_the_session_running() {
    let s = store().await;
    let project_id = project(&s).await.id;
    let factory = factory_for(&s, &project_id).await;
    let unit = opened_in(&s, &project_id, "ana").await;
    let running = started(&s, &unit, "ana").await;

    assert!(matches!(
        s.send_unit(&unit.id, "ana", &factory.id, "no-such-line")
            .await
            .unwrap(),
        Move::Refused(_)
    ));
    assert!(matches!(
        s.send_unit(
            &unit.id,
            "bob",
            &factory.id,
            &factory.lines[0].automation_id
        )
        .await
        .unwrap(),
        Move::Refused(_)
    ));
    assert_eq!(
        s.get_session(&running.id).await.unwrap().unwrap().state,
        State::Starting
    );
}

#[tokio::test]
async fn the_migration_adds_the_table_to_a_database_that_lacks_it() {
    let admin = sqlx::PgPool::connect(&dsn()).await.unwrap();
    let name = format!("fb_prev_{}", Uuid::new_v4().simple());
    admin
        .execute(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
        .await
        .unwrap();
    let base = dsn();
    let (head, query) = base
        .split_once('?')
        .map_or((base.as_str(), ""), |(h, q)| (h, q));
    let (server, _) = head.rsplit_once('/').unwrap();
    let previous = if query.is_empty() {
        format!("{server}/{name}")
    } else {
        format!("{server}/{name}?{query}")
    };

    let old = sqlx::PgPool::connect(&previous).await.unwrap();
    for statement in MIGRATIONS
        .iter()
        .filter(|m| !m.contains("workbench_sessions"))
    {
        old.execute(sqlx::AssertSqlSafe(*statement)).await.unwrap();
    }
    let missing: Option<String> =
        sqlx::query_scalar("SELECT to_regclass('workbench_sessions')::text")
            .fetch_one(&old)
            .await
            .unwrap();
    assert_eq!(missing, None);
    old.close().await;

    let migrated = PgStore::connect(&previous).await.unwrap();
    let unit = opened(&migrated, "ana").await;
    started(&migrated, &unit, "ana").await;
    migrated.pool().close().await;
    admin
        .execute(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {name} WITH (FORCE)"
        )))
        .await
        .unwrap();
}

#[tokio::test]
async fn advance_only_takes_the_next_step() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let first = started(&s, &unit, "ana").await;
    for (from, to) in [
        (State::Starting, State::Ready),
        (State::Starting, State::Failed),
        (State::Failed, State::Cloning),
        (State::Ready, State::Launching),
    ] {
        assert!(
            s.advance_session(&first.id, from, &Change::to(to))
                .await
                .is_err(),
            "{from} to {to}"
        );
    }
    assert_eq!(
        s.get_session(&first.id).await.unwrap().unwrap().state,
        State::Starting
    );
}

#[tokio::test]
async fn deleting_a_unit_deletes_it_with_its_ended_sessions_and_handoffs() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let first = started(&s, &unit, "ana").await;
    done(
        s.end_session(&first.id, State::Stopped, None, "")
            .await
            .unwrap(),
    );
    done(s.release_sandbox(&first.id).await.unwrap());
    let second = started(&s, &unit, "ana").await;
    done(
        s.end_session(&second.id, State::Failed, Some(Step::Boot), "no capacity")
            .await
            .unwrap(),
    );

    assert_eq!(
        s.delete_unit(&unit.id, "ana").await.unwrap(),
        Deletion::Deleted
    );

    assert_eq!(s.get_unit(&unit.id).await.unwrap(), None);
    assert_eq!(s.get_session(&first.id).await.unwrap(), None);
    assert_eq!(s.get_session(&second.id).await.unwrap(), None);
    assert_eq!(s.session_of_unit(&unit.id).await.unwrap(), None);
}

#[tokio::test]
async fn deleting_a_unit_that_holds_a_sandbox_is_refused_and_deletes_nothing() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let live = started(&s, &unit, "ana").await;
    let mut change = Change::to(State::Cloning);
    change.sandbox_id = Some("box-1".into());
    done(
        s.advance_session(&live.id, State::Starting, &change)
            .await
            .unwrap(),
    );

    assert_eq!(
        s.delete_unit(&unit.id, "ana").await.unwrap(),
        Deletion::SandboxHeld
    );

    assert!(s.get_unit(&unit.id).await.unwrap().is_some());
    assert!(s.get_session(&live.id).await.unwrap().is_some());
}

#[tokio::test]
async fn only_the_holder_deletes_a_unit_on_the_workbench() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    started(&s, &unit, "ana").await;

    assert_eq!(
        s.delete_unit(&unit.id, "bob").await.unwrap(),
        Deletion::NotOnWorkbench
    );
    assert_eq!(
        s.delete_unit("unit-nobody-knows", "ana").await.unwrap(),
        Deletion::Missing
    );
    assert!(s.get_unit(&unit.id).await.unwrap().is_some());
}

#[tokio::test]
async fn a_unit_in_a_factory_is_not_deleted() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let factory = {
        let project_id = unit.project_id.clone();
        let automation_id = id("auto");
        s.create_automation(&AutomationRecord {
            id: automation_id.clone(),
            name: "Build".into(),
            created_by: "ana".into(),
            sharing: "personal".into(),
            trigger: "{}".into(),
            nodes: "[]".into(),
            edges: "[]".into(),
            enabled: true,
            created_at: now(),
            updated_at: now(),
            ..AutomationRecord::default()
        })
        .await
        .unwrap();
        let factory = Factory {
            id: id("factory"),
            project_id,
            name: "Product factory".into(),
            entries: vec![],
            exits: Vec::new(),
            lines: vec![Line {
                at: None,
                kind: fb_storage::LineKind::Workflow,
                body: String::new(),
                harness: None,
                model: String::new(),
                router: None,
                automation_id,
                name: "Build".into(),
                skills: vec![],
                next: Vec::new(),
            }],
            created_by: "ana".into(),
            created_at: now(),
            updated_at: now(),
        };
        s.create_factory(&factory).await.unwrap();
        factory
    };
    let line = factory.lines[0].automation_id.clone();
    assert!(matches!(
        s.send_unit(&unit.id, "ana", &factory.id, &line)
            .await
            .unwrap(),
        Move::Moved(_)
    ));

    assert_eq!(
        s.delete_unit(&unit.id, "ana").await.unwrap(),
        Deletion::NotOnWorkbench
    );
}

#[tokio::test]
async fn starting_while_the_unit_is_deleted_ends_in_a_clean_answer() {
    let s = store().await;
    for _ in 0..25 {
        let unit = opened(&s, "ana").await;
        let new = session(&unit, "ana");
        let (started, deleted) =
            tokio::join!(s.start_session(&new), s.delete_unit(&unit.id, "ana"));
        assert!(
            matches!(started.unwrap(), Start::Started(_) | Start::NotOnWorkbench),
            "start"
        );
        assert_eq!(deleted.unwrap(), Deletion::Deleted);
        assert_eq!(s.get_unit(&unit.id).await.unwrap(), None);
        assert_eq!(s.session_of_unit(&unit.id).await.unwrap(), None);
    }
}
