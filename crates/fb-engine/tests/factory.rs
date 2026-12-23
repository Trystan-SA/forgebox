#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use chrono::{SubsecRound, Utc};
use fb_engine::factory::{Executor, Settings};
use fb_storage::{
    Factory, FactoryStore, Harness, Line, LineKind, PgStore, Place, Project, ProjectStore,
    RecordKind, RunStatus, Unit, UnitJournal, UnitRuns, UnitState, UnitStore,
};
use fb_workbench::{
    Checked, Checkout, Connections, Exec, MockCheckout, MockConnections, MockLines, MockPublisher,
    MockSandbox, Root, Sandbox, Token,
};
use uuid::Uuid;

async fn store() -> Arc<PgStore> {
    let dsn = std::env::var("FORGEBOX_TEST_DATABASE_URL")
        .expect("FORGEBOX_TEST_DATABASE_URL must point at a PostgreSQL with pgvector");
    Arc::new(PgStore::connect(&dsn).await.expect("connect and migrate"))
}

async fn arrived(s: &PgStore) -> Unit {
    let now = Utc::now().trunc_subsecs(6);
    let id = |prefix: &str| format!("{prefix}-{}", Uuid::new_v4());
    let project_id = id("project");
    s.create_project(&Project {
        name: "shop".into(),
        repository: format!("https://git.example.com/acme/{project_id}.git"),
        id: project_id.clone(),
        created_by: "smoke".into(),
        created_at: now,
        updated_at: now,
    })
    .await
    .unwrap();
    let line = id("line");
    let factory = Factory {
        id: id("factory"),
        project_id: project_id.clone(),
        name: "F".into(),
        entries: vec![],
        exits: vec![],
        lines: vec![Line {
            kind: LineKind::Agent,
            body: "Say hello".into(),
            harness: Some(Harness::ClaudeCode),
            model: "claude-haiku-5-5".into(),
            ..Line::workflow(&line, "Coder")
        }],
        created_by: "smoke".into(),
        created_at: now,
        updated_at: now,
    };
    s.create_factory(&factory).await.unwrap();
    let unit = Unit {
        id: id("unit"),
        project_id,
        title: "T".into(),
        request: "R".into(),
        branch: String::new(),
        place: Place::Factory,
        holder: String::new(),
        factory_id: factory.id.clone(),
        line_id: line,
        node_id: String::new(),
        state: Some(UnitState::InProgress),
        reason: String::new(),
        created_by: "smoke".into(),
        created_at: now,
        updated_at: now,
    };
    s.receive_request(&unit, "Manual (manual)", "R", &[])
        .await
        .unwrap();
    unit
}

fn executor(
    store: &Arc<PgStore>,
    sandbox: Arc<dyn Sandbox>,
    checkout: Arc<dyn Checkout>,
) -> Executor {
    let mut connections = MockConnections::new();
    connections
        .expect_token()
        .returning(|_, _| Ok(Some(Token::new("gho_fake"))));
    let connections: Arc<dyn Connections> = Arc::new(connections);
    let mut claude = fb_workbench::MockClaudeTokens::new();
    claude
        .expect_token()
        .returning(|_| Ok(Some(Token::new("sk-ant-oat01-fake"))));
    Executor {
        claude: Arc::new(claude),
        runs: store.clone(),
        journal: store.clone(),
        units: store.clone(),
        factories: store.clone(),
        projects: store.clone(),
        sandbox,
        checkout,
        publisher: Arc::new(MockPublisher::new()),
        connections,
        settings: Settings {
            image: "forgebox/workbench:latest".into(),
            allowed_domains: vec![],
            run_limit: Duration::from_secs(120),
            report_every: Duration::from_millis(50),
            lost_after: Duration::from_secs(3600),
        },
    }
}

fn checkout() -> Arc<dyn Checkout> {
    let mut checkout = MockCheckout::new();
    checkout.expect_checkout().returning(|_, _| {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "a").unwrap();
        Ok(Checked::new(
            dir,
            Root {
                files: vec!["a.txt".into()],
                package_json: None,
                forgebox_yml: None,
                apps: Vec::new(),
            },
        ))
    });
    Arc::new(checkout)
}

fn agent() -> Arc<dyn Sandbox> {
    let mut sandbox = MockSandbox::new();
    sandbox.expect_create().returning(|_| Ok("box".into()));
    sandbox.expect_copy_in().returning(|_, _| Ok(()));
    sandbox.expect_allow().returning(|_, _| Ok(()));
    sandbox.expect_destroy().returning(|_| Ok(()));
    sandbox.expect_exec().returning(|_, _| {
        Ok(Exec {
            success: true,
            output: String::new(),
        })
    });
    sandbox.expect_stream().returning(|_, _, _, _| {
        let mut left = vec![
            r#"{"type":"result","is_error":false,"result":"Hi","total_cost_usd":0.25}"#,
            r#"{"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"Hi"}],"usage":{"input_tokens":3}}}"#,
        ];
        let mut lines = MockLines::new();
        lines
            .expect_next_line()
            .returning(move || Ok(left.pop().map(str::to_owned)));
        lines.expect_finish().returning(|| {
            Ok(Exec {
                success: true,
                output: String::new(),
            })
        });
        Ok(Box::new(lines))
    });
    Arc::new(sandbox)
}

#[tokio::test]
async fn a_due_unit_is_run_journaled_and_left_waiting_in_postgres() {
    let store = store().await;
    let unit = arrived(&store).await;

    assert!(
        executor(&store, agent(), checkout())
            .run_next(&tokio_util::sync::CancellationToken::new())
            .await
            .unwrap()
    );

    let run = store.list_runs(&unit.id).await.unwrap().remove(0);
    assert_eq!(run.status, RunStatus::Succeeded);
    assert_eq!((run.meter.turns, run.meter.cost_usd), (1, Some(0.25)));
    let kinds: Vec<_> = store
        .list_journal(&unit.id)
        .await
        .unwrap()
        .into_iter()
        .map(|record| record.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            RecordKind::Received,
            RecordKind::Prompt,
            RecordKind::Output,
            RecordKind::Changes,
            RecordKind::State
        ]
    );
    let unit = store.get_unit(&unit.id).await.unwrap().unwrap();
    assert_eq!(unit.state, Some(UnitState::Waiting));
    assert_eq!(unit.reason, "The last line has finished");
}
