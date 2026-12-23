#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{DateTime, SubsecRound, Utc};
use fb_sdk::{AutomationRecord, AutomationStore};
use fb_storage::{
    Addition, Condition, Direction, Edit, Entry, EntryKind, Exit, ExitKind, Factory, FactoryStore,
    Harness, Line, Move, Note, PgStore, Place, Point, Project, ProjectStore, RecordKind, Removal,
    Revision, Search, Unit, UnitFilter, UnitJournal, UnitState, UnitStore,
};
use rstest::rstest;
use uuid::Uuid;

async fn store() -> PgStore {
    let dsn = std::env::var("FORGEBOX_TEST_DATABASE_URL")
        .expect("FORGEBOX_TEST_DATABASE_URL must point at a PostgreSQL with pgvector");
    PgStore::connect(&dsn).await.expect("connect and migrate")
}

fn id(prefix: &str) -> String {
    format!("{prefix}-{}", Uuid::new_v4())
}

fn now() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(6)
}

async fn automation(s: &PgStore, name: &str) -> String {
    let automation_id = id("auto");
    s.create_automation(&AutomationRecord {
        id: automation_id.clone(),
        name: name.to_owned(),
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
    automation_id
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

async fn factory(s: &PgStore, line_names: &[&str]) -> Factory {
    let project_id = project(s).await.id;
    factory_of(s, &project_id, line_names).await
}

async fn factory_of(s: &PgStore, project_id: &str, line_names: &[&str]) -> Factory {
    let mut lines = Vec::new();
    for name in line_names {
        lines.push(Line {
            at: None,
            kind: fb_storage::LineKind::Workflow,
            body: String::new(),
            harness: None,
            model: String::new(),
            router: None,
            automation_id: automation(s, name).await,
            name: (*name).to_owned(),
            skills: vec![],
            next: Vec::new(),
        });
    }
    let factory = Factory {
        id: id("factory"),
        project_id: project_id.to_owned(),
        name: "Product factory".into(),
        entries: vec![],
        exits: Vec::new(),
        lines,
        created_by: "ana".into(),
        created_at: now(),
        updated_at: now(),
    };
    s.create_factory(&factory).await.unwrap();
    factory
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
        request: "Reject an empty cart".into(),
        branch: "fix/empty-cart".into(),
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

async fn sent(s: &PgStore, holder: &str, factory: &Factory) -> Unit {
    let unit = opened_in(s, &factory.project_id, holder).await;
    let line = &factory.lines[0].automation_id;
    match s
        .send_unit(&unit.id, holder, &factory.id, line)
        .await
        .unwrap()
    {
        Move::Moved(unit) => unit,
        other => panic!("not sent: {other:?}"),
    }
}

async fn line_reports(s: &PgStore, unit_id: &str, state: UnitState, node: &str, reason: &str) {
    sqlx::query("UPDATE units_of_work SET state = $2, node_id = $3, reason = $4 WHERE id = $1")
        .bind(unit_id)
        .bind(state.as_str())
        .bind(node)
        .bind(reason)
        .execute(s.pool())
        .await
        .unwrap();
}

fn moved(outcome: Move) -> Unit {
    match outcome {
        Move::Moved(unit) => unit,
        other => panic!("not moved: {other:?}"),
    }
}

#[tokio::test]
async fn a_unit_is_stored_and_read_back() {
    let s = store().await;
    let unit = opened(&s, &id("holder")).await;
    assert_eq!(s.get_unit(&unit.id).await.unwrap(), Some(unit));
    assert_eq!(s.get_unit(&id("missing")).await.unwrap(), None);
}

#[tokio::test]
async fn list_keeps_the_holders_workbench_and_the_factories() {
    let s = store().await;
    let (ana, bob) = (id("ana"), id("bob"));
    let factory = factory(&s, &["Review"]).await;
    let other = factory_of(&s, &factory.project_id, &["Review"]).await;
    let mine = opened_in(&s, &factory.project_id, &ana).await;
    let bobs = opened_in(&s, &factory.project_id, &bob).await;
    let in_factory = sent(&s, &bob, &factory).await;
    let elsewhere = sent(&s, &bob, &other).await;

    let listed = |place: Option<Place>, factory_id: Option<&str>| {
        let (s, ana) = (s.clone(), ana.clone());
        let factory_id = factory_id.map(str::to_owned);
        async move {
            s.list_units(&UnitFilter {
                holder: ana,
                project_id: None,
                place,
                factory_id,
                ..UnitFilter::default()
            })
            .await
            .unwrap()
            .into_iter()
            .map(|u| u.id)
            .collect::<Vec<_>>()
        }
    };

    let all = listed(None, None).await;
    assert!(all.contains(&mine.id));
    assert!(all.contains(&in_factory.id));
    assert!(all.contains(&elsewhere.id));
    assert!(!all.contains(&bobs.id));

    assert_eq!(
        listed(Some(Place::Workbench), None).await,
        vec![mine.id.clone()]
    );
    let factories = listed(Some(Place::Factory), None).await;
    assert!(factories.contains(&in_factory.id) && !factories.contains(&mine.id));
    assert_eq!(
        listed(None, Some(&factory.id)).await,
        vec![in_factory.id.clone()]
    );
    assert!(
        listed(Some(Place::Workbench), Some(&factory.id))
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn send_enters_the_line_in_progress_and_records_the_handoff() {
    let s = store().await;
    let holder = id("holder");
    let factory = factory(&s, &["Ticket validation", "Review"]).await;
    let unit = opened_in(&s, &factory.project_id, &holder).await;
    let line = &factory.lines[1].automation_id;

    let in_factory = moved(
        s.send_unit(&unit.id, &holder, &factory.id, line)
            .await
            .unwrap(),
    );
    assert_eq!(in_factory.place, Place::Factory);
    assert_eq!(in_factory.holder, "");
    assert_eq!(in_factory.factory_id, factory.id);
    assert_eq!(&in_factory.line_id, line);
    assert_eq!(in_factory.node_id, "");
    assert_eq!(in_factory.state, Some(UnitState::InProgress));
    assert_eq!(in_factory.reason, "");
    assert_eq!(in_factory.title, unit.title);
    assert_eq!(s.get_unit(&unit.id).await.unwrap(), Some(in_factory));

    let history = s.list_handoffs(&unit.id).await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].direction, Direction::Send);
    assert_eq!(history[0].user_id, holder);
    assert_eq!(history[0].unit_id, unit.id);
    assert_eq!(history[0].factory_id, factory.id);
    assert_eq!(&history[0].line_id, line);
    assert_eq!(history[0].state, Some(UnitState::InProgress));
}

#[tokio::test]
async fn send_is_refused_from_another_workbench_or_to_a_foreign_line() {
    let s = store().await;
    let holder = id("holder");
    let factory = factory(&s, &["Review"]).await;
    let line = &factory.lines[0].automation_id;
    let unit = opened_in(&s, &factory.project_id, &holder).await;
    let foreign = self::factory(&s, &["Review"]).await;
    let foreign_line = &foreign.lines[0].automation_id;

    for (user, factory_id, line_id) in [
        ("someone-else", factory.id.as_str(), line.as_str()),
        (holder.as_str(), factory.id.as_str(), "not-a-line"),
        (holder.as_str(), "not-a-factory", line.as_str()),
        (holder.as_str(), foreign.id.as_str(), foreign_line.as_str()),
    ] {
        let outcome = s
            .send_unit(&unit.id, user, factory_id, line_id)
            .await
            .unwrap();
        assert_eq!(
            outcome,
            Move::Refused(unit.clone()),
            "{user} {factory_id} {line_id}"
        );
    }
    assert_eq!(
        s.send_unit(&id("missing"), &holder, &factory.id, line)
            .await
            .unwrap(),
        Move::Missing
    );
    assert!(s.list_handoffs(&unit.id).await.unwrap().is_empty());
}

#[rstest]
#[case(UnitState::Stalled)]
#[case(UnitState::Rejected)]
#[case(UnitState::Waiting)]
#[tokio::test]
async fn take_moves_the_unit_and_keeps_what_it_left_in_the_handoff(#[case] state: UnitState) {
    let s = store().await;
    let (sender, taker) = (id("sender"), id("taker"));
    let factory = factory(&s, &["Review"]).await;
    let unit = sent(&s, &sender, &factory).await;
    line_reports(&s, &unit.id, state, "node-7", "no test for the empty cart").await;

    let taken = moved(s.take_unit(&unit.id, &taker).await.unwrap());
    assert_eq!(taken.place, Place::Workbench);
    assert_eq!(taken.holder, taker);
    assert_eq!(taken.factory_id, "");
    assert_eq!(taken.line_id, "");
    assert_eq!(taken.node_id, "");
    assert_eq!(taken.state, None);
    assert_eq!(taken.reason, "no test for the empty cart");
    assert_eq!(s.get_unit(&unit.id).await.unwrap(), Some(taken));

    let history = s.list_handoffs(&unit.id).await.unwrap();
    let directions: Vec<Direction> = history.iter().map(|h| h.direction).collect();
    assert_eq!(directions, [Direction::Send, Direction::Take]);
    let left = &history[1];
    assert_eq!(left.user_id, taker);
    assert_eq!(left.factory_id, factory.id);
    assert_eq!(left.line_id, factory.lines[0].automation_id);
    assert_eq!(left.node_id, "node-7");
    assert_eq!(left.state, Some(state));
    assert_eq!(left.reason, "no test for the empty cart");
    assert!(history[0].at <= left.at);
}

#[rstest]
#[case(UnitState::InProgress)]
#[case(UnitState::Done)]
#[tokio::test]
async fn take_is_refused_while_the_line_holds_the_unit(#[case] state: UnitState) {
    let s = store().await;
    let sender = id("sender");
    let factory = factory(&s, &["Review"]).await;
    let unit = sent(&s, &sender, &factory).await;
    line_reports(&s, &unit.id, state, "", "").await;
    let before = s.get_unit(&unit.id).await.unwrap().unwrap();

    assert_eq!(
        s.take_unit(&unit.id, &sender).await.unwrap(),
        Move::Refused(before)
    );
    assert_eq!(s.list_handoffs(&unit.id).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_stalled_unit_is_relaunched_once_on_its_line() {
    let s = store().await;
    let person = id("person");
    let factory = factory(&s, &["Review"]).await;
    let unit = sent(&s, &person, &factory).await;
    line_reports(&s, &unit.id, UnitState::Stalled, "", "boom").await;

    let relaunched = moved(s.relaunch_unit(&unit.id, &person).await.unwrap());

    assert_eq!(relaunched.state, Some(UnitState::InProgress));
    assert_eq!(relaunched.reason, "");
    assert_eq!(relaunched.line_id, unit.line_id);
    let last = s.list_journal(&unit.id).await.unwrap().pop().unwrap();
    assert_eq!(last.actor, person);
    assert_eq!(last.from_state, Some(UnitState::Stalled));
    assert_eq!(last.to_state, Some(UnitState::InProgress));
    assert_eq!(
        s.relaunch_unit(&unit.id, &person).await.unwrap(),
        Move::Refused(relaunched)
    );
}

#[tokio::test]
async fn take_of_a_unit_on_a_workbench_or_of_no_unit_moves_nothing() {
    let s = store().await;
    let holder = id("holder");
    let unit = opened(&s, &holder).await;
    assert_eq!(
        s.take_unit(&unit.id, "someone-else").await.unwrap(),
        Move::Refused(unit)
    );
    assert_eq!(
        s.take_unit(&id("missing"), &holder).await.unwrap(),
        Move::Missing
    );
}

#[tokio::test]
async fn only_one_person_takes_a_unit() {
    let s = store().await;
    let factory = factory(&s, &["Review"]).await;
    let unit = sent(&s, &id("sender"), &factory).await;
    line_reports(&s, &unit.id, UnitState::Stalled, "", "iteration limit").await;

    let takers = (0..8).map(|i| {
        let (s, unit_id) = (s.clone(), unit.id.clone());
        tokio::spawn(async move { s.take_unit(&unit_id, &format!("taker-{i}")).await.unwrap() })
    });
    let mut winners = Vec::new();
    for taker in takers {
        if let Move::Moved(unit) = taker.await.unwrap() {
            winners.push(unit.holder);
        }
    }
    assert_eq!(winners.len(), 1, "{winners:?}");
    let stored = s.get_unit(&unit.id).await.unwrap().unwrap();
    assert_eq!(stored.holder, winners[0]);
    let takes = s
        .list_handoffs(&unit.id)
        .await
        .unwrap()
        .into_iter()
        .filter(|h| h.direction == Direction::Take)
        .count();
    assert_eq!(takes, 1);
}

#[tokio::test]
async fn reject_needs_a_unit_in_progress() {
    let s = store().await;
    let sender = id("sender");
    let factory = factory(&s, &["Review"]).await;
    let unit = sent(&s, &sender, &factory).await;

    let rejected = moved(
        s.reject_unit(&unit.id, "reviewer", "no acceptance criteria")
            .await
            .unwrap(),
    );
    assert_eq!(rejected.place, Place::Factory);
    assert_eq!(rejected.state, Some(UnitState::Rejected));
    assert_eq!(rejected.reason, "no acceptance criteria");
    assert_eq!(rejected.factory_id, factory.id);

    assert_eq!(
        s.reject_unit(&unit.id, "reviewer", "again").await.unwrap(),
        Move::Refused(rejected)
    );
    let on_workbench = opened(&s, &sender).await;
    assert_eq!(
        s.reject_unit(&on_workbench.id, "reviewer", "no")
            .await
            .unwrap(),
        Move::Refused(on_workbench)
    );
    assert_eq!(
        s.reject_unit(&id("missing"), "reviewer", "no")
            .await
            .unwrap(),
        Move::Missing
    );
    assert_eq!(s.list_handoffs(&unit.id).await.unwrap().len(), 1);
}

#[tokio::test]
async fn edit_changes_the_given_fields_on_the_holders_workbench_only() {
    let s = store().await;
    let holder = id("holder");
    let unit = opened(&s, &holder).await;

    let edited = moved(
        s.edit_unit(
            &unit.id,
            &holder,
            &Edit {
                title: Some("Empty cart".into()),
                request: None,
                branch: Some(String::new()),
            },
        )
        .await
        .unwrap(),
    );
    assert_eq!(edited.title, "Empty cart");
    assert_eq!(edited.request, unit.request);
    assert_eq!(edited.branch, "");
    assert!(edited.updated_at >= unit.updated_at);

    let edit = Edit {
        title: Some("theirs".into()),
        ..Edit::default()
    };
    assert_eq!(
        s.edit_unit(&unit.id, "someone-else", &edit).await.unwrap(),
        Move::Refused(edited)
    );
    let factory = factory(&s, &["Review"]).await;
    let in_factory = sent(&s, &holder, &factory).await;
    assert_eq!(
        s.edit_unit(&in_factory.id, &holder, &edit).await.unwrap(),
        Move::Refused(in_factory)
    );
    assert_eq!(
        s.edit_unit(&id("missing"), &holder, &edit).await.unwrap(),
        Move::Missing
    );
}

#[tokio::test]
async fn a_factory_keeps_its_lines_in_order_with_their_names() {
    let s = store().await;
    let factory = factory(&s, &["Ticket validation", "Development", "Review"]).await;

    assert_eq!(
        s.get_factory(&factory.id).await.unwrap(),
        Some(factory.clone())
    );
    assert_eq!(s.get_factory(&id("missing")).await.unwrap(), None);
    let listed = s.list_factories(None).await.unwrap();
    assert!(listed.contains(&factory));
    assert_eq!(
        s.list_factories(Some(&factory.project_id)).await.unwrap(),
        vec![factory.clone()]
    );
    assert!(
        s.list_factories(Some(&id("missing")))
            .await
            .unwrap()
            .is_empty()
    );

    s.delete_automation(&factory.lines[1].automation_id)
        .await
        .unwrap();
    let names: Vec<String> = s
        .get_factory(&factory.id)
        .await
        .unwrap()
        .unwrap()
        .lines
        .into_iter()
        .map(|l| l.name)
        .collect();
    assert_eq!(names, ["Ticket validation", "", "Review"]);
}

#[tokio::test]
async fn the_same_automation_can_be_a_line_of_two_factories() {
    let s = store().await;
    let first = factory(&s, &["Review"]).await;
    let second = Factory {
        id: id("factory"),
        name: "Bug factory".into(),
        ..first.clone()
    };
    s.create_factory(&second).await.unwrap();
    assert_eq!(s.get_factory(&second.id).await.unwrap(), Some(second));
}

#[tokio::test]
async fn a_factory_is_deleted_only_when_it_holds_no_unit() {
    let s = store().await;
    let holder = id("holder");
    let factory = factory(&s, &["Review"]).await;
    let unit = sent(&s, &holder, &factory).await;

    assert_eq!(s.delete_factory(&factory.id).await.unwrap(), Removal::InUse);
    assert!(s.get_factory(&factory.id).await.unwrap().is_some());

    line_reports(&s, &unit.id, UnitState::Rejected, "", "no").await;
    moved(s.take_unit(&unit.id, &holder).await.unwrap());
    assert_eq!(
        s.delete_factory(&factory.id).await.unwrap(),
        Removal::Removed
    );
    assert_eq!(s.get_factory(&factory.id).await.unwrap(), None);
    assert_eq!(
        s.delete_factory(&factory.id).await.unwrap(),
        Removal::Missing
    );
    assert_eq!(s.list_handoffs(&unit.id).await.unwrap().len(), 2);
}

#[tokio::test]
async fn list_keeps_one_project() {
    let s = store().await;
    let holder = id("holder");
    let factory = factory(&s, &["Review"]).await;
    let mine = opened_in(&s, &factory.project_id, &holder).await;
    let in_factory = sent(&s, &holder, &factory).await;
    let elsewhere = opened(&s, &holder).await;

    let listed = |project_id: Option<String>| {
        let (s, holder) = (s.clone(), holder.clone());
        async move {
            s.list_units(&UnitFilter {
                holder,
                project_id,
                ..UnitFilter::default()
            })
            .await
            .unwrap()
            .into_iter()
            .map(|u| u.id)
            .collect::<Vec<_>>()
        }
    };

    assert_eq!(
        listed(Some(factory.project_id.clone())).await,
        vec![mine.id.clone(), in_factory.id.clone()]
    );
    assert_eq!(
        listed(Some(elsewhere.project_id.clone())).await,
        vec![elsewhere.id.clone()]
    );
    assert!(listed(Some(id("missing"))).await.is_empty());
    let all = listed(None).await;
    for unit in [&mine, &in_factory, &elsewhere] {
        assert!(all.contains(&unit.id));
    }
}

#[tokio::test]
async fn a_project_is_stored_and_listed_oldest_first() {
    let s = store().await;
    let first = project(&s).await;
    let second = project(&s).await;

    assert_eq!(s.get_project(&first.id).await.unwrap(), Some(first.clone()));
    assert_eq!(s.get_project(&id("missing")).await.unwrap(), None);
    let listed: Vec<String> = s
        .list_projects()
        .await
        .unwrap()
        .into_iter()
        .map(|p| p.id)
        .filter(|id| *id == first.id || *id == second.id)
        .collect();
    assert_eq!(listed, [first.id, second.id]);
}

#[tokio::test]
async fn the_same_repository_is_added_once() {
    let s = store().await;
    let first = project(&s).await;
    let again = Project {
        id: id("project"),
        name: "other name".into(),
        ..first.clone()
    };
    assert_eq!(s.create_project(&again).await.unwrap(), Addition::Duplicate);
    assert_eq!(s.get_project(&again.id).await.unwrap(), None);
    assert_eq!(s.get_project(&first.id).await.unwrap(), Some(first));
}

#[tokio::test]
async fn a_unit_or_a_factory_needs_an_existing_project() {
    let s = store().await;
    let at = now();
    let unit = Unit {
        id: id("unit"),
        project_id: id("missing"),
        title: "Orphan".into(),
        request: String::new(),
        branch: String::new(),
        place: Place::Workbench,
        holder: "ana".into(),
        factory_id: String::new(),
        line_id: String::new(),
        node_id: String::new(),
        state: None,
        reason: String::new(),
        created_by: "ana".into(),
        created_at: at,
        updated_at: at,
    };
    assert!(s.create_unit(&unit).await.is_err());
    let factory = Factory {
        id: id("factory"),
        project_id: id("missing"),
        name: "Orphan".into(),
        entries: vec![],
        exits: Vec::new(),
        lines: Vec::new(),
        created_by: "ana".into(),
        created_at: at,
        updated_at: at,
    };
    assert!(s.create_factory(&factory).await.is_err());
    assert_eq!(s.get_factory(&factory.id).await.unwrap(), None);
}

#[tokio::test]
async fn a_project_is_deleted_only_when_it_holds_nothing() {
    let s = store().await;
    let holder = id("holder");

    let with_unit = project(&s).await;
    opened_in(&s, &with_unit.id, &holder).await;
    assert_eq!(
        s.delete_project(&with_unit.id).await.unwrap(),
        Removal::InUse
    );

    let with_factory = project(&s).await;
    let factory = factory_of(&s, &with_factory.id, &["Review"]).await;
    assert_eq!(
        s.delete_project(&with_factory.id).await.unwrap(),
        Removal::InUse
    );
    assert!(s.get_project(&with_factory.id).await.unwrap().is_some());

    assert_eq!(
        s.delete_factory(&factory.id).await.unwrap(),
        Removal::Removed
    );
    assert_eq!(
        s.delete_project(&with_factory.id).await.unwrap(),
        Removal::Removed
    );
    assert_eq!(s.get_project(&with_factory.id).await.unwrap(), None);
    assert_eq!(
        s.delete_project(&with_factory.id).await.unwrap(),
        Removal::Missing
    );
}

const TABLES_BEFORE_PROJECTS: [&str; 3] = [
    "CREATE TABLE factories (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        created_by TEXT NOT NULL,
        created_at TIMESTAMPTZ NOT NULL,
        updated_at TIMESTAMPTZ NOT NULL
    )",
    "CREATE TABLE factory_lines (
        factory_id TEXT NOT NULL REFERENCES factories(id) ON DELETE CASCADE,
        automation_id TEXT NOT NULL,
        position INTEGER NOT NULL,
        PRIMARY KEY (factory_id, automation_id)
    )",
    "CREATE TABLE units_of_work (
        id TEXT PRIMARY KEY,
        title TEXT NOT NULL,
        request TEXT NOT NULL DEFAULT '',
        branch TEXT NOT NULL DEFAULT '',
        place TEXT NOT NULL,
        holder TEXT NOT NULL DEFAULT '',
        factory_id TEXT,
        line_id TEXT,
        node_id TEXT NOT NULL DEFAULT '',
        state TEXT NOT NULL DEFAULT '',
        reason TEXT NOT NULL DEFAULT '',
        created_by TEXT NOT NULL,
        created_at TIMESTAMPTZ NOT NULL,
        updated_at TIMESTAMPTZ NOT NULL,
        FOREIGN KEY (factory_id, line_id) REFERENCES factory_lines(factory_id, automation_id)
    )",
];

#[tokio::test]
async fn migration_adds_the_project_to_tables_created_before_projects() {
    let admin = store().await;
    let dsn = std::env::var("FORGEBOX_TEST_DATABASE_URL").unwrap();
    let (server, rest) = dsn.rsplit_once('/').unwrap();
    let options = rest.split_once('?').map_or("", |(_, options)| options);
    let database = format!("before_projects_{}", Uuid::new_v4().simple());
    let old_dsn = format!("{server}/{database}?{options}");
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}")))
        .execute(admin.pool())
        .await
        .unwrap();

    let old = sqlx::PgPool::connect(&old_dsn).await.unwrap();
    for statement in TABLES_BEFORE_PROJECTS {
        sqlx::query(statement).execute(&old).await.unwrap();
    }
    old.close().await;

    let s = PgStore::connect(&old_dsn)
        .await
        .expect("migrate old tables");
    let required: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.columns
         WHERE column_name = 'project_id' AND is_nullable = 'NO'
           AND table_name IN ('factories', 'units_of_work')
         ORDER BY table_name",
    )
    .fetch_all(s.pool())
    .await
    .unwrap();
    assert_eq!(required, ["factories", "units_of_work"]);

    let factory = factory(&s, &["Review"]).await;
    let unit = sent(&s, "ana", &factory).await;
    assert_eq!(unit.project_id, factory.project_id);
    s.migrate().await.unwrap();
    assert_eq!(s.get_unit(&unit.id).await.unwrap(), Some(unit));

    s.pool().close().await;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DROP DATABASE {database} WITH (FORCE)"
    )))
    .execute(admin.pool())
    .await
    .unwrap();
}

#[tokio::test]
async fn migrating_twice_keeps_the_schema() {
    let s = store().await;
    s.migrate().await.unwrap();
    let unit = opened(&s, &id("holder")).await;
    s.migrate().await.unwrap();
    assert_eq!(s.get_unit(&unit.id).await.unwrap(), Some(unit));
}

fn entry(kind: EntryKind, name: &str) -> Entry {
    Entry {
        at: None,
        id: id("entry"),
        kind,
        name: name.to_owned(),
        line_id: String::new(),
        detached: false,
        form: None,
    }
}

fn exit(kind: ExitKind, name: &str) -> Exit {
    Exit {
        at: None,
        id: id("exit"),
        kind,
        name: name.to_owned(),
        line_ids: Vec::new(),
        detached: false,
        harness: (kind == ExitKind::PullRequest).then_some(Harness::ClaudeCode),
        model: String::new(),
        body: String::new(),
    }
}

fn revised(revision: Revision) -> Factory {
    match revision {
        Revision::Revised(factory) => *factory,
        other => panic!("expected a revised factory, got {other:?}"),
    }
}

#[tokio::test]
async fn a_factory_keeps_its_entries_in_order() {
    let s = store().await;
    let mut built = factory(&s, &["Review"]).await;
    let second = Factory {
        id: id("factory"),
        entries: vec![
            entry(EntryKind::Manual, "Product team"),
            entry(EntryKind::Sentry, "Sentry errors"),
            entry(EntryKind::Linear, "Backlog"),
        ],
        exits: vec![
            exit(ExitKind::Message, "Tell the team"),
            exit(ExitKind::Merge, "Merge"),
        ],
        lines: vec![],
        ..built.clone()
    };
    s.create_factory(&second).await.unwrap();
    built.entries = vec![];
    assert_eq!(
        s.get_factory(&second.id).await.unwrap(),
        Some(second.clone())
    );
    let listed = s.list_factories(Some(&second.project_id)).await.unwrap();
    assert!(listed.contains(&second));
    assert!(
        listed
            .iter()
            .any(|f| f.id == built.id && f.entries.is_empty())
    );
}

#[tokio::test]
async fn a_revision_replaces_name_entries_and_line_order_and_keeps_what_stays() {
    let s = store().await;
    let first = factory(&s, &["Ticket review", "Code"]).await;
    let review = automation(&s, "Review").await;
    let (ticket, code) = (
        first.lines[0].automation_id.clone(),
        first.lines[1].automation_id.clone(),
    );
    let entries = vec![entry(EntryKind::Notion, "Backlog")];
    let exits = vec![exit(ExitKind::PullRequest, "Open a pull request")];
    let at = now();

    let revision = s
        .revise_factory(
            &first.id,
            "Bug factory",
            &entries,
            &exits,
            &workflows(&[review.clone(), code.clone(), ticket.clone()]),
            at,
        )
        .await
        .unwrap();
    let after = revised(revision);

    assert_eq!(after.name, "Bug factory");
    assert_eq!(after.entries, entries);
    assert_eq!(after.exits, exits);
    assert_eq!(after.updated_at, at);
    assert_eq!(after.created_at, first.created_at);
    assert_eq!(
        after
            .lines
            .iter()
            .map(|l| (l.automation_id.as_str(), l.name.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (review.as_str(), "Review"),
            (code.as_str(), "Code"),
            (ticket.as_str(), "Ticket review"),
        ]
    );
    assert_eq!(s.get_factory(&first.id).await.unwrap(), Some(after));

    let emptied = revised(
        s.revise_factory(&first.id, "Bug factory", &[], &[], &[], now())
            .await
            .unwrap(),
    );
    assert!(emptied.entries.is_empty() && emptied.lines.is_empty());
}

#[tokio::test]
async fn an_entry_keeps_the_line_it_feeds() {
    let s = store().await;
    let built = factory(&s, &["Ticket review", "Code"]).await;
    let code = built.lines[1].automation_id.clone();
    let feeding = Entry {
        line_id: code.clone(),
        ..entry(EntryKind::Sentry, "Sentry errors")
    };
    let free = entry(EntryKind::Manual, "Product team");

    let after = revised(
        s.revise_factory(
            &built.id,
            "Product factory",
            &[feeding.clone(), free.clone()],
            &[],
            &workflows(&[built.lines[0].automation_id.clone(), code.clone()]),
            now(),
        )
        .await
        .unwrap(),
    );

    assert_eq!(after.entries, vec![feeding, free]);
    assert_eq!(after.entries[0].line_id, code);
    assert_eq!(after.entries[1].line_id, "");
    assert_eq!(s.get_factory(&built.id).await.unwrap(), Some(after));
}

#[tokio::test]
async fn a_revision_keeps_the_units_of_a_line_that_stays() {
    let s = store().await;
    let holder = id("holder");
    let built = factory(&s, &["Review", "Code"]).await;
    let unit = sent(&s, &holder, &built).await;
    let (review, code) = (
        built.lines[0].automation_id.clone(),
        built.lines[1].automation_id.clone(),
    );

    let after = revised(
        s.revise_factory(
            &built.id,
            "Renamed",
            &[],
            &[],
            &workflows(&[code, review.clone()]),
            now(),
        )
        .await
        .unwrap(),
    );

    assert_eq!(after.lines[1].automation_id, review);
    let held = s.get_unit(&unit.id).await.unwrap().unwrap();
    assert_eq!(held.factory_id, built.id);
    assert_eq!(held.line_id, review);
    assert_eq!(held.place, Place::Factory);
}

#[tokio::test]
async fn a_revision_refuses_to_remove_a_line_that_holds_a_unit_and_changes_nothing() {
    let s = store().await;
    let holder = id("holder");
    let built = factory(&s, &["Review", "Code"]).await;
    sent(&s, &holder, &built).await;
    let code = built.lines[1].automation_id.clone();
    let added = automation(&s, "Deploy").await;

    let outcome = s
        .revise_factory(
            &built.id,
            "Renamed",
            &[entry(EntryKind::Manual, "Product team")],
            &[exit(ExitKind::Merge, "Merge")],
            &workflows(&[code, added]),
            now(),
        )
        .await
        .unwrap();

    assert_eq!(outcome, Revision::InUse);
    assert_eq!(s.get_factory(&built.id).await.unwrap(), Some(built));
}

#[tokio::test]
async fn a_revision_of_an_unknown_factory_is_missing() {
    let s = store().await;
    assert_eq!(
        s.revise_factory(&id("nope"), "x", &[], &[], &[], now())
            .await
            .unwrap(),
        Revision::Missing
    );
}

fn workflows(ids: &[String]) -> Vec<Line> {
    ids.iter().map(|id| Line::workflow(id, "")).collect()
}

#[tokio::test]
async fn script_and_agent_lines_are_stored_in_order_with_their_content() {
    let s = store().await;
    let built = factory(&s, &["Ticket review"]).await;
    let review = built.lines[0].clone();
    let script = Line::custom("script-1", "script", "Lint", "make lint\n", "", "").unwrap();
    let agent = Line::custom(
        "agent-1",
        "agent",
        "Triage",
        "Sort it",
        "codex",
        "gpt-5-codex",
    )
    .unwrap();
    let lines = vec![script.clone(), review.clone(), agent.clone()];

    let after = revised(
        s.revise_factory(&built.id, "Product factory", &[], &[], &lines, now())
            .await
            .unwrap(),
    );

    assert_eq!(after.lines, lines);
    assert_eq!(s.get_factory(&built.id).await.unwrap(), Some(after));

    let edited = Line::custom("script-1", "script", "Lint", "make fmt\n", "", "").unwrap();
    let again = revised(
        s.revise_factory(
            &built.id,
            "Product factory",
            &[],
            &[],
            std::slice::from_ref(&edited),
            now(),
        )
        .await
        .unwrap(),
    );
    assert_eq!(again.lines, vec![edited]);
}

#[tokio::test]
async fn nodes_keep_the_place_they_were_given() {
    let s = store().await;
    let built = factory(&s, &["Ticket review"]).await;
    let placed_line = Line {
        at: Some(Point { x: 300, y: -40 }),
        ..built.lines[0].clone()
    };
    let placed_entry = Entry {
        at: Some(Point { x: 10, y: 20 }),
        ..entry(EntryKind::Manual, "Team")
    };
    let placed_exit = Exit {
        at: Some(Point { x: 900, y: 5 }),
        ..exit(ExitKind::Merge, "Merge")
    };
    let loose = entry(EntryKind::Sentry, "Sentry");

    let after = revised(
        s.revise_factory(
            &built.id,
            "Product factory",
            &[placed_entry.clone(), loose.clone()],
            std::slice::from_ref(&placed_exit),
            std::slice::from_ref(&placed_line),
            now(),
        )
        .await
        .unwrap(),
    );

    assert_eq!(after.lines[0].at, placed_line.at);
    assert_eq!(after.entries[0].at, placed_entry.at);
    assert_eq!(after.entries[1].at, None);
    assert_eq!(after.exits[0].at, placed_exit.at);
    assert_eq!(s.get_factory(&built.id).await.unwrap(), Some(after));
}

#[tokio::test]
async fn an_exit_keeps_the_line_that_feeds_it() {
    let s = store().await;
    let built = factory(&s, &["Ticket review", "Code"]).await;
    let first = built.lines[0].automation_id.clone();
    let fed = Exit {
        line_ids: vec![first.clone()],
        ..exit(ExitKind::Merge, "Merge")
    };
    let after = revised(
        s.revise_factory(
            &built.id,
            "Product factory",
            &[],
            std::slice::from_ref(&fed),
            &built.lines,
            now(),
        )
        .await
        .unwrap(),
    );
    assert_eq!(after.exits[0].line_ids, vec![first]);
    assert_eq!(s.get_factory(&built.id).await.unwrap(), Some(after));
}

fn kinds(records: &[fb_storage::UnitRecord]) -> Vec<RecordKind> {
    records.iter().map(|r| r.kind).collect()
}

#[tokio::test]
async fn opening_a_unit_writes_its_request_in_the_journal() {
    let s = store().await;
    let unit = opened(&s, "ana").await;
    let journal = s.list_journal(&unit.id).await.unwrap();
    assert_eq!(kinds(&journal), [RecordKind::Opened]);
    assert_eq!(journal[0].actor, "ana");
    assert_eq!(journal[0].text, "Reject an empty cart");
    assert_eq!(journal[0].unit_id, unit.id);
    assert_eq!(journal[0].factory_id, "");
}

#[tokio::test]
async fn a_unit_can_be_replayed_from_its_first_request_to_its_last_state() {
    let s = store().await;
    let factory = factory(&s, &["Triage", "Code"]).await;
    let (triage, code) = (
        factory.lines[0].automation_id.clone(),
        factory.lines[1].automation_id.clone(),
    );
    let unit = sent(&s, "ana", &factory).await;

    let thinking = "First I read the ticket.\nThen I look at the cart code.";
    let noted = s
        .note_unit(&unit.id, "Triage", Note::Thought, thinking)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(noted.kind, RecordKind::Thought);
    assert_eq!(noted.line_id, triage);
    assert_eq!(noted.text, thinking);
    s.note_unit(&unit.id, "Triage", Note::Output, "Looks like a bug")
        .await
        .unwrap();
    s.note_unit(&unit.id, "Triage", Note::Changes, "diff --git a/x b/x")
        .await
        .unwrap();
    let advanced = moved(s.advance_unit(&unit.id, &code, "Triage").await.unwrap());
    assert_eq!(advanced.line_id, code);
    moved(
        s.transition_unit(&unit.id, "Code", UnitState::Waiting, "Which branch?")
            .await
            .unwrap(),
    );
    moved(
        s.transition_unit(&unit.id, "ana", UnitState::InProgress, "")
            .await
            .unwrap(),
    );
    let crashed = moved(
        s.transition_unit(
            &unit.id,
            "Code",
            UnitState::Stalled,
            "container exited with 137",
        )
        .await
        .unwrap(),
    );
    assert_eq!(crashed.reason, "container exited with 137");
    moved(s.take_unit(&unit.id, "ana").await.unwrap());

    let journal = s.list_journal(&unit.id).await.unwrap();
    assert_eq!(
        kinds(&journal),
        [
            RecordKind::Opened,
            RecordKind::Sent,
            RecordKind::Thought,
            RecordKind::Output,
            RecordKind::Changes,
            RecordKind::Moved,
            RecordKind::State,
            RecordKind::State,
            RecordKind::Failed,
            RecordKind::Taken,
        ]
    );
    assert!(journal.windows(2).all(|pair| pair[0].at <= pair[1].at));
    let sent = &journal[1];
    assert_eq!(
        (sent.line_id.as_str(), sent.to_state),
        (triage.as_str(), Some(UnitState::InProgress))
    );
    let moves = &journal[5];
    assert_eq!(moves.from_line_id, triage);
    assert_eq!(moves.line_id, code);
    assert_eq!(moves.actor, "Triage");
    let asked = &journal[6];
    assert_eq!(
        (asked.from_state, asked.to_state, asked.text.as_str()),
        (
            Some(UnitState::InProgress),
            Some(UnitState::Waiting),
            "Which branch?"
        )
    );
    let failed = &journal[8];
    assert_eq!(
        (failed.from_state, failed.to_state, failed.text.as_str()),
        (
            Some(UnitState::InProgress),
            Some(UnitState::Stalled),
            "container exited with 137"
        )
    );
    let taken = &journal[9];
    assert_eq!(taken.actor, "ana");
    assert_eq!(taken.from_state, Some(UnitState::Stalled));
    assert_eq!(taken.to_state, None);
    assert_eq!(taken.text, "container exited with 137");
    assert_eq!(taken.line_id, code);
}

#[tokio::test]
async fn a_rejection_is_written_with_who_and_why() {
    let s = store().await;
    let factory = factory(&s, &["Review"]).await;
    let unit = sent(&s, "ana", &factory).await;
    moved(s.reject_unit(&unit.id, "bob", "no criteria").await.unwrap());
    let journal = s.list_journal(&unit.id).await.unwrap();
    let last = journal.last().unwrap();
    assert_eq!(last.kind, RecordKind::State);
    assert_eq!(last.actor, "bob");
    assert_eq!(last.text, "no criteria");
    assert_eq!(
        (last.from_state, last.to_state),
        (Some(UnitState::InProgress), Some(UnitState::Rejected))
    );

    assert!(matches!(
        s.reject_unit(&unit.id, "bob", "again").await.unwrap(),
        Move::Refused(_)
    ));
    assert_eq!(s.list_journal(&unit.id).await.unwrap().len(), journal.len());
}

#[rstest]
#[case(UnitState::InProgress, UnitState::Done)]
#[case(UnitState::Done, UnitState::InProgress)]
#[case(UnitState::Rejected, UnitState::InProgress)]
#[case(UnitState::Waiting, UnitState::Done)]
#[case(UnitState::Stalled, UnitState::Done)]
#[tokio::test]
async fn a_change_the_rules_refuse_writes_nothing(#[case] from: UnitState, #[case] to: UnitState) {
    let s = store().await;
    let factory = factory(&s, &["Review"]).await;
    let unit = sent(&s, "ana", &factory).await;
    line_reports(&s, &unit.id, from, "", "").await;
    let before = s.list_journal(&unit.id).await.unwrap().len();

    let outcome = s
        .transition_unit(&unit.id, "Review", to, "r")
        .await
        .unwrap();
    if from.can_become(to) {
        assert!(matches!(outcome, Move::Moved(_)));
        assert_eq!(s.list_journal(&unit.id).await.unwrap().len(), before + 1);
    } else {
        assert!(matches!(outcome, Move::Refused(_)));
        assert_eq!(s.list_journal(&unit.id).await.unwrap().len(), before);
    }
}

#[tokio::test]
async fn a_move_is_refused_to_the_same_line_a_foreign_line_or_a_unit_not_in_progress() {
    let s = store().await;
    let factory = factory(&s, &["Triage", "Code"]).await;
    let other = self::factory(&s, &["Elsewhere"]).await;
    let unit = sent(&s, "ana", &factory).await;
    let before = s.list_journal(&unit.id).await.unwrap().len();

    for line in [
        factory.lines[0].automation_id.clone(),
        other.lines[0].automation_id.clone(),
        id("nope"),
    ] {
        assert!(matches!(
            s.advance_unit(&unit.id, &line, "Triage").await.unwrap(),
            Move::Refused(_)
        ));
    }
    line_reports(&s, &unit.id, UnitState::Waiting, "", "").await;
    assert!(matches!(
        s.advance_unit(&unit.id, &factory.lines[1].automation_id, "Triage")
            .await
            .unwrap(),
        Move::Refused(_)
    ));
    assert_eq!(
        s.advance_unit(&id("missing"), &factory.lines[1].automation_id, "Triage")
            .await
            .unwrap(),
        Move::Missing
    );
    assert_eq!(s.list_journal(&unit.id).await.unwrap().len(), before);
}

#[tokio::test]
async fn a_note_needs_a_unit_in_a_factory_and_a_text_kept_whole() {
    let s = store().await;
    let factory = factory(&s, &["Review"]).await;
    let on_bench = opened(&s, "ana").await;
    assert!(
        s.note_unit(&on_bench.id, "x", Note::Thought, "hm")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        s.note_unit(&id("missing"), "x", Note::Output, "hm")
            .await
            .unwrap()
            .is_none()
    );

    let unit = sent(&s, "ana", &factory).await;
    assert!(
        s.note_unit(&unit.id, "x", Note::Thought, "  ")
            .await
            .is_err()
    );
    let long = "é".repeat(fb_storage::MAX_RECORD_TEXT / 2);
    assert_eq!(long.len(), fb_storage::MAX_RECORD_TEXT);
    let kept = s
        .note_unit(&unit.id, "Review", Note::Thought, &long)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(kept.text, long);
    assert!(
        s.note_unit(&unit.id, "Review", Note::Thought, &format!("{long}x"))
            .await
            .is_err()
    );
    assert_eq!(kinds(&s.list_journal(&unit.id).await.unwrap()).len(), 3);
}

#[tokio::test]
async fn a_record_keeps_the_usage_of_the_response_it_starts() {
    let s = store().await;
    let factory = factory(&s, &["Review"]).await;
    let unit = sent(&s, "ana", &factory).await;
    let noted = s
        .note_unit(&unit.id, "Review", Note::Thought, "hm")
        .await
        .unwrap()
        .unwrap();
    let usage = fb_storage::Usage {
        input_tokens: 2,
        cache_read_tokens: 3,
        cache_write_tokens: 4,
        output_tokens: 5,
    };

    s.meter_record(&noted.id, usage).await.unwrap();

    let kept = s.list_journal(&unit.id).await.unwrap();
    assert_eq!(kept.last().unwrap().usage, Some(usage));
    assert!(kept[..kept.len() - 1].iter().all(|r| r.usage.is_none()));
    assert!(s.meter_record(&noted.id, usage).await.is_err());
    assert!(s.meter_record(&id("missing"), usage).await.is_err());
}

#[tokio::test]
async fn a_received_request_is_a_unit_in_the_line_and_its_first_record() {
    let s = store().await;
    let factory = factory(&s, &["Triage"]).await;
    let text = "Customers report a 500\non an empty cart.";
    let received = Unit {
        id: id("unit"),
        project_id: factory.project_id.clone(),
        title: fb_storage::title_of(text),
        request: text.into(),
        branch: String::new(),
        place: Place::Factory,
        holder: String::new(),
        factory_id: factory.id.clone(),
        line_id: factory.lines[0].automation_id.clone(),
        node_id: String::new(),
        state: Some(UnitState::InProgress),
        reason: String::new(),
        created_by: "ana".into(),
        created_at: now(),
        updated_at: now(),
    };
    s.receive_request(&received, "Product team (manual)", &received.request, &[])
        .await
        .unwrap();
    assert_eq!(
        s.get_unit(&received.id).await.unwrap(),
        Some(received.clone())
    );
    let journal = s.list_journal(&received.id).await.unwrap();
    assert_eq!(kinds(&journal), [RecordKind::Received]);
    assert_eq!(journal[0].actor, "Product team (manual)");
    assert_eq!(journal[0].text, text);
    assert_eq!(journal[0].to_state, Some(UnitState::InProgress));
    assert_eq!(journal[0].line_id, received.line_id);
    assert_eq!(journal[0].factory_id, factory.id);
}

#[tokio::test]
async fn a_request_that_cannot_be_stored_leaves_no_record() {
    let s = store().await;
    let factory = factory(&s, &["Triage"]).await;
    let lost = Unit {
        id: id("unit"),
        project_id: factory.project_id.clone(),
        title: "t".into(),
        request: "r".into(),
        branch: String::new(),
        place: Place::Factory,
        holder: String::new(),
        factory_id: factory.id.clone(),
        line_id: id("not-a-line"),
        node_id: String::new(),
        state: Some(UnitState::InProgress),
        reason: String::new(),
        created_by: "ana".into(),
        created_at: now(),
        updated_at: now(),
    };
    assert!(s.receive_request(&lost, "entry", "r", &[]).await.is_err());
    assert_eq!(s.get_unit(&lost.id).await.unwrap(), None);
    assert!(s.list_journal(&lost.id).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_router_line_keeps_its_routes_filters_and_targets() {
    let s = store().await;
    let built = factory(&s, &["Ticket review"]).await;
    let review = built.lines[0].clone();
    let route = fb_storage::Route {
        name: "bug".into(),
        when: String::new(),
        condition: Some(Condition {
            path: "user.kind".into(),
            op: fb_storage::RouterOp::Contains,
            value: "bug".into(),
        }),
        to: vec!["script-1".into(), review.automation_id.clone()],
        keep: vec!["title".into(), "user.name".into()],
    };
    let router = fb_storage::Router::new("json", vec![route], vec!["script-1".into()]).unwrap();
    let triage = Line::routing("router-1", "Triage", "", "", "", router).unwrap();
    let script = Line::custom("script-1", "script", "Fix", "make fix\n", "", "").unwrap();
    let agent_router = fb_storage::Router::new(
        "agent",
        vec![fb_storage::Route {
            name: "ship".into(),
            when: "ready to merge".into(),
            to: vec!["script-1".into()],
            ..fb_storage::Route::default()
        }],
        vec![],
    )
    .unwrap();
    let chooser = Line::routing(
        "router-2",
        "Chooser",
        "Pick the routes",
        "claude_code",
        "claude-opus-5-5",
        agent_router,
    )
    .unwrap();
    let lines = vec![triage, script, review, chooser];

    let after = revised(
        s.revise_factory(&built.id, "Product factory", &[], &[], &lines, now())
            .await
            .unwrap(),
    );
    assert_eq!(after.lines, lines);
    assert_eq!(s.get_factory(&built.id).await.unwrap(), Some(after));
    assert_eq!(
        s.list_factories(None)
            .await
            .unwrap()
            .into_iter()
            .find(|f| f.id == built.id)
            .unwrap()
            .lines[0]
            .router
            .as_ref()
            .unwrap()
            .routes[0]
            .keep,
        ["title", "user.name"]
    );

    let plain = Line::custom("script-1", "script", "Fix", "make fix\n", "", "").unwrap();
    let again = revised(
        s.revise_factory(
            &built.id,
            "Product factory",
            &[],
            &[],
            std::slice::from_ref(&plain),
            now(),
        )
        .await
        .unwrap(),
    );
    assert_eq!(again.lines, vec![plain]);
    assert!(again.lines[0].router.is_none());
}

fn received_unit(factory: &Factory, request: &str) -> Unit {
    Unit {
        id: id("unit"),
        project_id: factory.project_id.clone(),
        title: "t".into(),
        request: request.into(),
        branch: String::new(),
        place: Place::Factory,
        holder: String::new(),
        factory_id: factory.id.clone(),
        line_id: factory.lines[0].automation_id.clone(),
        node_id: String::new(),
        state: Some(UnitState::InProgress),
        reason: String::new(),
        created_by: "ana".into(),
        created_at: now(),
        updated_at: now(),
    }
}

#[tokio::test]
async fn images_sent_with_a_request_are_stored_with_the_unit_and_read_back() {
    let s = store().await;
    let factory = factory(&s, &["Triage"]).await;
    let unit = received_unit(&factory, "SHOT: a.png");
    let png = fb_storage::Attachment {
        id: id("att"),
        name: "a.png".into(),
        media_type: "image/png".into(),
        bytes: vec![137, 80, 78, 71, 0, 255],
    };
    let jpg = fb_storage::Attachment {
        id: id("att"),
        name: "b.jpg".into(),
        media_type: "image/jpeg".into(),
        bytes: vec![1, 2, 3],
    };
    s.receive_request(
        &unit,
        "Form (manual)",
        "{\"shot\": 1}",
        &[png.clone(), jpg.clone()],
    )
    .await
    .unwrap();

    let listed = s.list_attachments(&unit.id).await.unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|a| (a.name.as_str(), a.media_type.as_str(), a.size))
            .collect::<Vec<_>>(),
        [("a.png", "image/png", 6), ("b.jpg", "image/jpeg", 3)]
    );
    assert_eq!(
        s.get_attachment(&unit.id, &png.id).await.unwrap(),
        Some(png.clone())
    );
    assert_eq!(
        s.get_attachment(&unit.id, &jpg.id).await.unwrap(),
        Some(jpg)
    );
    assert_eq!(s.get_attachment("other-unit", &png.id).await.unwrap(), None);
    assert_eq!(s.get_attachment(&unit.id, "missing").await.unwrap(), None);
    assert_eq!(
        s.list_journal(&unit.id).await.unwrap()[0].text,
        "{\"shot\": 1}"
    );
}

#[tokio::test]
async fn a_request_that_fails_stores_no_image() {
    let s = store().await;
    let factory = factory(&s, &["Triage"]).await;
    let mut unit = received_unit(&factory, "r");
    unit.line_id = id("not-a-line");
    let stray = fb_storage::Attachment {
        id: id("att"),
        name: "a.png".into(),
        media_type: "image/png".into(),
        bytes: vec![1],
    };
    assert!(
        s.receive_request(&unit, "entry", "r", std::slice::from_ref(&stray))
            .await
            .is_err()
    );
    assert_eq!(s.get_attachment(&unit.id, &stray.id).await.unwrap(), None);
}

#[tokio::test]
async fn a_manual_entry_keeps_its_form_fields_in_order() {
    let s = store().await;
    let built = factory(&s, &["Triage"]).await;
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
    let mut manual = entry(EntryKind::Manual, "Product team");
    manual.form = Some(form.clone());
    let plain = entry(EntryKind::Manual, "Plain");

    let after = revised(
        s.revise_factory(
            &built.id,
            "Product factory",
            &[manual.clone(), plain.clone()],
            &[],
            &built.lines,
            now(),
        )
        .await
        .unwrap(),
    );
    assert_eq!(after.entries, vec![manual, plain]);
    assert_eq!(after.entries[0].form.as_ref().unwrap(), &form);
    assert_eq!(s.get_factory(&built.id).await.unwrap(), Some(after));
}

#[tokio::test]
async fn a_pull_request_exit_keeps_its_harness_and_model() {
    let s = store().await;
    let built = factory(&s, &["Triage"]).await;
    let gemini = Exit {
        harness: Some(Harness::GeminiCli),
        model: "gemini-2.5-pro".into(),
        ..exit(ExitKind::PullRequest, "Open PR")
    };
    let default = exit(ExitKind::PullRequest, "Default PR");
    let merge = exit(ExitKind::Merge, "Merge");
    let after = revised(
        s.revise_factory(
            &built.id,
            "Product factory",
            &[],
            &[gemini.clone(), default.clone(), merge.clone()],
            &built.lines,
            now(),
        )
        .await
        .unwrap(),
    );
    assert_eq!(after.exits, vec![gemini, default, merge]);
    assert_eq!(s.get_factory(&built.id).await.unwrap(), Some(after));
}

#[tokio::test]
async fn a_disconnected_entry_and_exit_stay_disconnected() {
    let s = store().await;
    let built = factory(&s, &["Triage"]).await;
    let loose_entry = Entry {
        detached: true,
        ..entry(EntryKind::Manual, "Loose")
    };
    let fed_entry = entry(EntryKind::Sentry, "Default");
    let loose_exit = Exit {
        detached: true,
        ..exit(ExitKind::Merge, "Loose")
    };
    let after = revised(
        s.revise_factory(
            &built.id,
            "Product factory",
            &[loose_entry.clone(), fed_entry.clone()],
            std::slice::from_ref(&loose_exit),
            &built.lines,
            now(),
        )
        .await
        .unwrap(),
    );
    assert_eq!(after.entries, vec![loose_entry, fed_entry]);
    assert_eq!(after.exits, vec![loose_exit]);
    assert!(after.entries[0].detached && !after.entries[1].detached);
    assert_eq!(s.get_factory(&built.id).await.unwrap(), Some(after));
}

fn linked(ids: &[String], next: &[(usize, &[usize])]) -> Vec<Line> {
    let mut lines = workflows(ids);
    for (from, targets) in next {
        lines[*from].next = targets.iter().map(|to| ids[*to].clone()).collect();
    }
    lines
}

fn line_ids(factory: &Factory) -> Vec<String> {
    factory
        .lines
        .iter()
        .map(|l| l.automation_id.clone())
        .collect()
}

#[tokio::test]
async fn the_links_of_a_line_are_stored_and_read_back() {
    let s = store().await;
    let built = factory(&s, &["One", "Two", "Three"]).await;
    let ids = line_ids(&built);
    assert!(built.lines.iter().all(|l| l.next.is_empty()));

    let after = revised(
        s.revise_factory(
            &built.id,
            "Product factory",
            &[],
            &[],
            &linked(&ids, &[(0, &[1, 2]), (1, &[2])]),
            now(),
        )
        .await
        .unwrap(),
    );

    assert_eq!(after.lines[0].next, vec![ids[1].clone(), ids[2].clone()]);
    assert_eq!(after.lines[1].next, vec![ids[2].clone()]);
    assert!(after.lines[2].next.is_empty());
    assert_eq!(s.get_factory(&built.id).await.unwrap(), Some(after.clone()));
    let listed = s.list_factories(Some(&built.project_id)).await.unwrap();
    assert_eq!(listed, vec![after]);
}

#[tokio::test]
async fn a_line_can_be_unlinked_and_a_link_can_be_replaced() {
    let s = store().await;
    let built = factory(&s, &["One", "Two", "Three"]).await;
    let ids = line_ids(&built);
    s.revise_factory(
        &built.id,
        "Product factory",
        &[],
        &[],
        &linked(&ids, &[(0, &[1]), (1, &[2])]),
        now(),
    )
    .await
    .unwrap();

    let after = revised(
        s.revise_factory(
            &built.id,
            "Product factory",
            &[],
            &[],
            &linked(&ids, &[(0, &[2])]),
            now(),
        )
        .await
        .unwrap(),
    );

    assert_eq!(after.lines[0].next, vec![ids[2].clone()]);
    assert!(after.lines[1].next.is_empty());
}

#[rstest]
#[case::unknown_line(vec![(0, vec![2])], "line links to an unknown line")]
#[case::itself(vec![(0, vec![0])], "line links to itself")]
#[case::twice(vec![(0, vec![1, 1])], "line links twice")]
#[case::cycle(vec![(0, vec![1]), (1, vec![0])], "links make a cycle")]
#[tokio::test]
async fn links_that_break_a_rule_change_nothing(
    #[case] next: Vec<(usize, Vec<usize>)>,
    #[case] reason: &str,
) {
    let s = store().await;
    let built = factory(&s, &["One", "Two"]).await;
    let mut ids = line_ids(&built);
    ids.push("ghost".into());
    let borrowed: Vec<(usize, &[usize])> = next
        .iter()
        .map(|(from, to)| (*from, to.as_slice()))
        .collect();
    let lines = linked(&ids[..2], &[])
        .into_iter()
        .enumerate()
        .map(|(at, mut line)| {
            if let Some((_, to)) = borrowed.iter().find(|(from, _)| *from == at) {
                line.next = to.iter().map(|t| ids[*t].clone()).collect();
            }
            line
        })
        .collect::<Vec<_>>();

    let err = s
        .revise_factory(&built.id, "Renamed", &[], &[], &lines, now())
        .await
        .unwrap_err();

    assert!(err.to_string().contains(reason), "{err}");
    assert_eq!(s.get_factory(&built.id).await.unwrap(), Some(built));
}

#[tokio::test]
async fn a_line_cannot_be_dropped_while_another_still_links_to_it() {
    let s = store().await;
    let built = factory(&s, &["One", "Two"]).await;
    let ids = line_ids(&built);
    s.revise_factory(
        &built.id,
        "Product factory",
        &[],
        &[],
        &linked(&ids, &[(0, &[1])]),
        now(),
    )
    .await
    .unwrap();

    let mut kept = workflows(&ids[..1]);
    kept[0].next = vec![ids[1].clone()];
    let err = s
        .revise_factory(&built.id, "Product factory", &[], &[], &kept, now())
        .await;
    assert!(err.is_err());

    let after = revised(
        s.revise_factory(
            &built.id,
            "Product factory",
            &[],
            &[],
            &workflows(&ids[..1]),
            now(),
        )
        .await
        .unwrap(),
    );
    assert_eq!(after.lines.len(), 1);
    assert!(after.lines[0].next.is_empty());
}

#[tokio::test]
async fn the_links_migration_keeps_the_chain_the_entries_and_the_exits_of_an_old_factory() {
    let admin = store().await;
    let schema = format!("links_{}", Uuid::new_v4().simple());
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
        .execute(admin.pool())
        .await
        .unwrap();
    let dsn = std::env::var("FORGEBOX_TEST_DATABASE_URL").unwrap();
    let separator = if dsn.contains('?') { '&' } else { '?' };
    let own = format!("{dsn}{separator}options=-c%20search_path%3D{schema}%2Cpublic");
    let s = PgStore::connect(&own).await.unwrap();
    migration_of_an_old_factory(&s).await;
    s.close().await;
    sqlx::query(sqlx::AssertSqlSafe(format!("DROP SCHEMA {schema} CASCADE")))
        .execute(admin.pool())
        .await
        .unwrap();
}

async fn migration_of_an_old_factory(s: &PgStore) {
    let project_id = project(s).await.id;
    let built = factory_of(s, &project_id, &["One", "Router", "Two", "Three"]).await;
    let ids = line_ids(&built);
    let fed = entry(EntryKind::Manual, "Team");
    let detached = Entry {
        detached: true,
        ..entry(EntryKind::Manual, "Aside")
    };
    let closing = exit(ExitKind::Merge, "Merge");
    let old_fed = exit(ExitKind::Message, "Notify");
    let aside = Exit {
        detached: true,
        ..exit(ExitKind::Message, "Aside")
    };
    s.revise_factory(
        &built.id,
        "Product factory",
        &[fed.clone(), detached.clone()],
        &[closing.clone(), old_fed.clone(), aside.clone()],
        &workflows(&ids),
        now(),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE factory_exits SET line_id = $2 WHERE id = $1")
        .bind(&old_fed.id)
        .bind(&ids[0])
        .execute(s.pool())
        .await
        .unwrap();
    sqlx::query(
        "UPDATE factory_lines SET kind = 'router' WHERE factory_id = $1 AND automation_id = $2",
    )
    .bind(&built.id)
    .bind(&ids[1])
    .execute(s.pool())
    .await
    .unwrap();
    sqlx::query("ALTER TABLE factory_lines DROP COLUMN next")
        .execute(s.pool())
        .await
        .unwrap();
    sqlx::query("ALTER TABLE factory_exits DROP COLUMN line_ids")
        .execute(s.pool())
        .await
        .unwrap();

    s.migrate().await.unwrap();

    let after = s.get_factory(&built.id).await.unwrap().unwrap();
    let next: Vec<Vec<String>> = after.lines.iter().map(|l| l.next.clone()).collect();
    assert_eq!(
        next,
        vec![vec![ids[1].clone()], vec![], vec![ids[3].clone()], vec![]]
    );
    assert_eq!(after.entries[0].line_id, ids[0]);
    assert_eq!(after.entries[1].line_id, "");
    assert!(after.entries[1].detached);
    assert_eq!(after.exits[0].line_ids, vec![ids[3].clone()]);
    assert_eq!(after.exits[1].line_ids, vec![ids[0].clone()]);
    assert!(after.exits[2].line_ids.is_empty());
    assert!(after.exits[2].detached);

    let unlinked = {
        let mut lines = after.lines.clone();
        lines[0].next.clear();
        lines[1].kind = fb_storage::LineKind::Workflow;
        lines
    };
    s.revise_factory(
        &built.id,
        "Product factory",
        &after.entries,
        &after.exits,
        &unlinked,
        now(),
    )
    .await
    .unwrap();
    s.migrate().await.unwrap();
    let again = s.get_factory(&built.id).await.unwrap().unwrap();
    assert!(again.lines[0].next.is_empty());
}

#[tokio::test]
async fn an_exit_is_fed_by_several_lines_and_keeps_them_in_order() {
    let s = store().await;
    let built = factory(&s, &["One", "Two", "Three"]).await;
    let ids = line_ids(&built);
    let joined = Exit {
        line_ids: vec![ids[2].clone(), ids[0].clone()],
        ..exit(ExitKind::Merge, "Merge")
    };

    let after = revised(
        s.revise_factory(
            &built.id,
            "Product factory",
            &[],
            std::slice::from_ref(&joined),
            &workflows(&ids),
            now(),
        )
        .await
        .unwrap(),
    );

    assert_eq!(
        after.exits[0].line_ids,
        vec![ids[2].clone(), ids[0].clone()]
    );
    assert_eq!(s.get_factory(&built.id).await.unwrap(), Some(after.clone()));
    assert_eq!(
        s.list_factories(Some(&built.project_id)).await.unwrap(),
        vec![after]
    );
}

#[rstest]
#[case::unknown_line(vec!["ghost"], "exit feeds an unknown line: ghost")]
#[case::unknown_among_known(vec!["first", "ghost"], "exit feeds an unknown line: ghost")]
#[tokio::test]
async fn an_exit_fed_by_a_line_that_is_not_there_changes_nothing(
    #[case] fed: Vec<&str>,
    #[case] reason: &str,
) {
    let s = store().await;
    let built = factory(&s, &["One"]).await;
    let first = built.lines[0].automation_id.clone();
    let line_ids: Vec<String> = fed
        .iter()
        .map(|id| {
            if *id == "first" {
                first.clone()
            } else {
                (*id).to_owned()
            }
        })
        .collect();
    let broken = Exit {
        line_ids,
        ..exit(ExitKind::Merge, "Merge")
    };

    let err = s
        .revise_factory(
            &built.id,
            "Renamed",
            &[],
            std::slice::from_ref(&broken),
            &built.lines,
            now(),
        )
        .await
        .unwrap_err();

    assert!(err.to_string().contains(reason), "{err}");
    assert_eq!(s.get_factory(&built.id).await.unwrap(), Some(built));
}

#[tokio::test]
async fn search_finds_requests_by_text_state_date_and_page() {
    let s = store().await;
    let holder = id("holder");
    let factory = factory(&s, &["Review"]).await;
    let project = factory.project_id.clone();
    let day = |n: i64| now() - chrono::Duration::days(n);

    let mut made = Vec::new();
    for (title, request, state, age) in [
        ("Dark mode", "Add a dark mode toggle", UnitState::Done, 400),
        (
            "Cart crash",
            "Fix 100% of the empty cart_crash",
            UnitState::Stalled,
            20,
        ),
        (
            "Rename",
            "Rename Projects to Workspaces",
            UnitState::InProgress,
            2,
        ),
        ("Emails", "Dark theme for emails", UnitState::Done, 1),
    ] {
        let unit = sent(&s, &holder, &factory).await;
        sqlx::query(
            "UPDATE units_of_work SET title = $2, request = $3, state = $4, created_at = $5 WHERE id = $1",
        )
        .bind(&unit.id)
        .bind(title)
        .bind(request)
        .bind(state.as_str())
        .bind(day(age))
        .execute(s.pool())
        .await
        .unwrap();
        made.push(unit.id);
    }

    let found = |search: Search| {
        let (s, holder, project) = (s.clone(), holder.clone(), project.clone());
        async move {
            s.list_units(&UnitFilter {
                holder,
                project_id: Some(project),
                place: Some(Place::Factory),
                search,
                ..UnitFilter::default()
            })
            .await
            .unwrap()
            .into_iter()
            .map(|u| u.title)
            .collect::<Vec<_>>()
        }
    };
    let text = |text: &str| Search {
        text: text.into(),
        ..Search::default()
    };

    assert_eq!(
        found(Search::default()).await,
        ["Dark mode", "Cart crash", "Rename", "Emails"]
    );
    assert_eq!(found(text("DARK")).await, ["Dark mode", "Emails"]);
    assert_eq!(found(text("100%")).await, ["Cart crash"]);
    assert_eq!(found(text("cart_crash")).await, ["Cart crash"]);
    assert_eq!(found(text("cart.crash")).await, Vec::<String>::new());
    assert_eq!(found(text("%")).await, ["Cart crash"]);
    assert_eq!(
        found(Search {
            state: Some(UnitState::Done),
            ..Search::default()
        })
        .await,
        ["Dark mode", "Emails"]
    );
    assert_eq!(
        found(Search {
            since: Some(day(30)),
            ..Search::default()
        })
        .await,
        ["Cart crash", "Rename", "Emails"]
    );
    assert_eq!(
        found(Search {
            text: "dark".into(),
            state: Some(UnitState::Done),
            since: Some(day(30)),
            newest_first: true,
            limit: Some(1),
            ..Search::default()
        })
        .await,
        ["Emails"]
    );
    assert_eq!(
        found(Search {
            newest_first: true,
            limit: Some(2),
            offset: 1,
            ..Search::default()
        })
        .await,
        ["Rename", "Cart crash"]
    );
}
