#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{DateTime, SubsecRound, Utc};
use fb_sdk::{AutomationRecord, AutomationStore};
use fb_storage::{
    Addition, Direction, Edit, Factory, FactoryStore, Line, Move, PgStore, Place, Project,
    ProjectStore, Removal, Unit, UnitFilter, UnitState, UnitStore,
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
            automation_id: automation(s, name).await,
            name: (*name).to_owned(),
            skills: vec![],
        });
    }
    let factory = Factory {
        id: id("factory"),
        project_id: project_id.to_owned(),
        name: "Product factory".into(),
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
        s.reject_unit(&unit.id, "no acceptance criteria")
            .await
            .unwrap(),
    );
    assert_eq!(rejected.place, Place::Factory);
    assert_eq!(rejected.state, Some(UnitState::Rejected));
    assert_eq!(rejected.reason, "no acceptance criteria");
    assert_eq!(rejected.factory_id, factory.id);

    assert_eq!(
        s.reject_unit(&unit.id, "again").await.unwrap(),
        Move::Refused(rejected)
    );
    let on_workbench = opened(&s, &sender).await;
    assert_eq!(
        s.reject_unit(&on_workbench.id, "no").await.unwrap(),
        Move::Refused(on_workbench)
    );
    assert_eq!(
        s.reject_unit(&id("missing"), "no").await.unwrap(),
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
