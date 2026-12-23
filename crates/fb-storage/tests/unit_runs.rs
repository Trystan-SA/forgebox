#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use chrono::{SubsecRound, Utc};
use fb_storage::{
    Factory, FactoryStore, Given, Harness, Line, LineAnswer, LineKind, Move, Note, PgStore, Place,
    Progress, Project, ProjectStore, RecordKind, RunEnd, RunStatus, Signal, Then, Unit,
    UnitJournal, UnitRun, UnitRuns, UnitState, UnitStore,
};
use fb_workbench::Meter;
use tokio::sync::Mutex;
use uuid::Uuid;

static CLAIMS: Mutex<()> = Mutex::const_new(());

async fn store() -> PgStore {
    let dsn = std::env::var("FORGEBOX_TEST_DATABASE_URL")
        .expect("FORGEBOX_TEST_DATABASE_URL must point at a PostgreSQL with pgvector");
    PgStore::connect(&dsn).await.expect("connect and migrate")
}

fn id(prefix: &str) -> String {
    format!("{prefix}-{}", Uuid::new_v4())
}

async fn arrived(s: &PgStore, harness: Harness) -> Unit {
    let now = Utc::now().trunc_subsecs(6);
    let project_id = id("project");
    s.create_project(&Project {
        name: "shop".into(),
        repository: format!("https://git.example.com/acme/{project_id}.git"),
        id: project_id.clone(),
        created_by: "ana".into(),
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
            body: "Do it".into(),
            harness: Some(harness),
            model: "claude-haiku-5-5".into(),
            ..Line::workflow(&line, "Coder")
        }],
        created_by: "ana".into(),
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
        created_by: "ana".into(),
        created_at: now,
        updated_at: now,
    };
    s.receive_request(&unit, "Manual (manual)", "R", &[])
        .await
        .unwrap();
    unit
}

fn ended(run: &UnitRun, status: RunStatus, error: &str, then: Then) -> RunEnd {
    RunEnd {
        status,
        error: error.into(),
        meter: run.meter.clone(),
        then,
    }
}

async fn stored(s: &PgStore, unit: &Unit) -> Unit {
    s.get_unit(&unit.id).await.unwrap().unwrap()
}

async fn claim(s: &PgStore, unit: &Unit) -> Option<UnitRun> {
    s.claim_run(Some(&unit.id)).await.unwrap()
}

#[tokio::test]
async fn an_arrival_on_a_claude_line_is_claimed_once() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::ClaudeCode).await;

    let run = claim(&s, &unit).await.unwrap();

    assert_eq!(run.status, RunStatus::Running);
    assert_eq!(
        (run.line_name.as_str(), run.model.as_str()),
        ("Coder", "claude-haiku-5-5")
    );
    assert_eq!(run.meter, Meter::default());
    assert_eq!(claim(&s, &unit).await, None);
    s.finish_run(
        &run.id,
        &ended(&run, RunStatus::Failed, "boom", Then::Nothing),
    )
    .await
    .unwrap();
    assert_eq!(claim(&s, &unit).await, None);
}

#[tokio::test]
async fn a_unit_back_to_work_is_a_new_arrival() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::ClaudeCode).await;
    let run = claim(&s, &unit).await.unwrap();
    s.finish_run(
        &run.id,
        &ended(&run, RunStatus::Failed, "boom", Then::Nothing),
    )
    .await
    .unwrap();
    s.transition_unit(&unit.id, "Coder", UnitState::Stalled, "boom")
        .await
        .unwrap();
    assert_eq!(claim(&s, &unit).await, None);
    s.transition_unit(&unit.id, "ana", UnitState::InProgress, "")
        .await
        .unwrap();

    assert!(claim(&s, &unit).await.is_some());
    assert_eq!(s.list_runs(&unit.id).await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_line_of_another_harness_is_not_due() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::Codex).await;
    assert_eq!(claim(&s, &unit).await, None);
}

#[tokio::test]
async fn two_workers_never_both_claim_a_unit() {
    let _claims = CLAIMS.lock().await;
    let s = Arc::new(store().await);
    let unit = arrived(&s, Harness::ClaudeCode).await;
    let tries: Vec<_> = (0..8)
        .map(|_| {
            let (s, id) = (s.clone(), unit.id.clone());
            tokio::spawn(async move { s.claim_run(Some(&id)).await.unwrap() })
        })
        .collect();
    let mut claimed = 0;
    for one in tries {
        claimed += usize::from(one.await.unwrap().is_some());
    }
    assert_eq!(claimed, 1);
}

#[tokio::test]
async fn a_report_keeps_the_figures_and_says_whether_the_run_is_still_wanted() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::ClaudeCode).await;
    let run = claim(&s, &unit).await.unwrap();
    let progress = Progress {
        agent_working: false,
        model: "claude-haiku-5-5".into(),
        activity: "Bash: ls".into(),
        sandbox_id: "fb-wb-1".into(),
        meter: Meter {
            turns: 2,
            tool_calls: 1,
            input_tokens: 3,
            cache_read_tokens: 4,
            cache_write_tokens: 5,
            output_tokens: 6,
            context_tokens: 12,
            context_window: 200_000,
            cost_usd: Some(0.5),
        },
    };

    assert_eq!(
        s.report_run(&run.id, &progress).await.unwrap(),
        Signal::Proceed
    );
    let kept = s.list_runs(&unit.id).await.unwrap().remove(0);
    assert_eq!(kept.meter, progress.meter);
    assert_eq!(kept.activity, "Bash: ls");

    s.reject_unit(&unit.id, "ana", "no").await.unwrap();
    assert_eq!(
        s.report_run(&run.id, &progress).await.unwrap(),
        Signal::Stop
    );
}

#[tokio::test]
async fn an_ended_run_is_dated_and_cannot_end_twice() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::ClaudeCode).await;
    let run = claim(&s, &unit).await.unwrap();

    s.finish_run(
        &run.id,
        &ended(&run, RunStatus::Succeeded, "", Then::Nothing),
    )
    .await
    .unwrap();
    let late = ended(&run, RunStatus::Failed, "late", Then::Stall("late".into()));
    s.finish_run(&run.id, &late).await.unwrap();

    let kept = s.list_runs(&unit.id).await.unwrap().remove(0);
    assert_eq!(kept.status, RunStatus::Succeeded);
    assert!(kept.ended_at.is_some());
    assert_eq!(stored(&s, &unit).await.state, Some(UnitState::InProgress));
}

#[tokio::test]
async fn a_run_not_reported_has_lost_its_worker() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::ClaudeCode).await;
    let run = claim(&s, &unit).await.unwrap();
    let dsn = std::env::var("FORGEBOX_TEST_DATABASE_URL").unwrap();
    let pool = sqlx::PgPool::connect(&dsn).await.unwrap();
    sqlx::query("UPDATE unit_runs SET reported_at = NOW() - INTERVAL '2 hours' WHERE id = $1")
        .bind(&run.id)
        .execute(&pool)
        .await
        .unwrap();

    let lost = s
        .lose_runs(3600, "the worker running it was lost")
        .await
        .unwrap();

    let mine = lost.iter().find(|one| one.id == run.id).unwrap();
    assert_eq!(mine.status, RunStatus::Failed);
    assert_eq!(mine.error, "the worker running it was lost");
    let unit = stored(&s, &unit).await;
    assert_eq!(unit.state, Some(UnitState::Stalled));
    assert_eq!(unit.reason, "the worker running it was lost");
}

#[tokio::test]
async fn actions_and_results_are_written_in_the_journal() {
    let s = store().await;
    let unit = arrived(&s, Harness::Codex).await;
    s.note_unit(&unit.id, "Coder", Note::Action, "Bash: ls")
        .await
        .unwrap();
    s.note_unit(&unit.id, "Coder", Note::Result, "a.txt")
        .await
        .unwrap();
    let kinds: Vec<_> = s
        .list_journal(&unit.id)
        .await
        .unwrap()
        .into_iter()
        .map(|record| record.kind)
        .collect();
    assert_eq!(
        kinds,
        [RecordKind::Received, RecordKind::Action, RecordKind::Result]
    );
}

#[tokio::test]
async fn a_finished_run_changes_its_unit_with_it() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::ClaudeCode).await;
    let run = claim(&s, &unit).await.unwrap();

    let waits = Then::Wait("The last line has finished".into());
    s.finish_run(&run.id, &ended(&run, RunStatus::Succeeded, "", waits))
        .await
        .unwrap();

    let unit = stored(&s, &unit).await;
    assert_eq!(unit.state, Some(UnitState::Waiting));
    assert_eq!(unit.reason, "The last line has finished");
}

#[tokio::test]
async fn a_run_of_an_earlier_arrival_is_no_longer_wanted_and_changes_nothing() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::ClaudeCode).await;
    let run = claim(&s, &unit).await.unwrap();
    s.transition_unit(&unit.id, "Coder", UnitState::Stalled, "stop")
        .await
        .unwrap();
    s.transition_unit(&unit.id, "ana", UnitState::InProgress, "")
        .await
        .unwrap();

    assert_eq!(
        s.report_run(&run.id, &Progress::default()).await.unwrap(),
        Signal::Stop
    );
    assert_eq!(claim(&s, &unit).await, None);
    let stall = ended(&run, RunStatus::Failed, "boom", Then::Stall("boom".into()));
    s.finish_run(&run.id, &stall).await.unwrap();

    assert_eq!(stored(&s, &unit).await.state, Some(UnitState::InProgress));
    let kept = s.list_runs(&unit.id).await.unwrap().remove(0);
    assert_eq!(kept.status, RunStatus::Stopped);
    assert!(claim(&s, &unit).await.is_some());
}

#[tokio::test]
async fn the_longest_waiting_unit_is_claimed_first() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    while s.claim_run(None).await.unwrap().is_some() {}
    let first = arrived(&s, Harness::ClaudeCode).await;
    arrived(&s, Harness::ClaudeCode).await;

    let run = s.claim_run(None).await.unwrap().unwrap();

    assert_eq!(run.unit_id, first.id);
}

#[tokio::test]
async fn a_run_is_paused_resumed_then_stopped_by_a_cancel() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::ClaudeCode).await;
    let run = s.claim_run(Some(&unit.id)).await.unwrap().unwrap();
    let progress = Progress::default();

    assert!(s.set_paused(&unit.id, true).await.unwrap());
    assert_eq!(
        s.report_run(&run.id, &progress).await.unwrap(),
        Signal::Pause
    );
    assert!(s.list_runs(&unit.id).await.unwrap()[0].paused);
    assert!(s.set_paused(&unit.id, false).await.unwrap());
    assert_eq!(
        s.report_run(&run.id, &progress).await.unwrap(),
        Signal::Proceed
    );

    s.cancel_unit(&unit.id, "ana").await.unwrap();

    assert_eq!(
        s.report_run(&run.id, &progress).await.unwrap(),
        Signal::Stop
    );
    let stored = s.get_unit(&unit.id).await.unwrap().unwrap();
    assert_eq!(stored.state, Some(UnitState::Stalled));
    assert_eq!(stored.reason, "Cancelled");
}

#[tokio::test]
async fn a_replayed_run_is_claimed_with_what_it_was_given() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::ClaudeCode).await;
    let run = claim(&s, &unit).await.unwrap();
    let given = Given {
        answer: "Plan".into(),
        changes: "diff --git a/x b/x\n".into(),
        origin: "line-a".into(),
        answers: vec![LineAnswer {
            line_id: "line-a".into(),
            line_name: "Coder".into(),
            text: "Done".into(),
        }],
    };
    s.keep_given(&run.id, &given).await.unwrap();
    let busy = s.replay_unit(&unit.id, "ana", &run.id).await.unwrap();
    assert!(!matches!(busy, Move::Moved(_)));
    s.finish_run(
        &run.id,
        &ended(&run, RunStatus::Failed, "boom", Then::Stall("boom".into())),
    )
    .await
    .unwrap();
    let foreign = s
        .replay_unit(&unit.id, "ana", "run-of-nobody")
        .await
        .unwrap();
    assert!(!matches!(foreign, Move::Moved(_)));

    let outcome = s.replay_unit(&unit.id, "ana", &run.id).await.unwrap();

    assert!(matches!(outcome, Move::Moved(_)));
    assert_eq!(stored(&s, &unit).await.state, Some(UnitState::InProgress));
    let again = claim(&s, &unit).await.unwrap();
    assert_ne!(again.id, run.id);
    assert_eq!(again.given, given);
}

#[tokio::test]
async fn a_unit_on_a_workbench_is_replayed_only_by_its_holder() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::ClaudeCode).await;
    let run = claim(&s, &unit).await.unwrap();
    s.finish_run(
        &run.id,
        &ended(&run, RunStatus::Failed, "boom", Then::Stall("boom".into())),
    )
    .await
    .unwrap();
    s.take_unit(&unit.id, "ana").await.unwrap();

    let stranger = s.replay_unit(&unit.id, "bob", &run.id).await.unwrap();
    assert!(!matches!(stranger, Move::Moved(_)));
    let holder = s.replay_unit(&unit.id, "ana", &run.id).await.unwrap();

    assert!(matches!(holder, Move::Moved(_)));
    let back = stored(&s, &unit).await;
    assert_eq!(
        (back.place, back.line_id),
        (Place::Factory, unit.line_id.clone())
    );
    assert_eq!(s.list_handoffs(&unit.id).await.unwrap().len(), 2);
}

async fn failed(s: &PgStore, unit: &Unit) -> UnitRun {
    let run = claim(s, unit).await.unwrap();
    s.finish_run(
        &run.id,
        &ended(&run, RunStatus::Failed, "boom", Then::Stall("boom".into())),
    )
    .await
    .unwrap();
    run
}

#[tokio::test]
async fn the_run_that_follows_a_paused_run_is_paused() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::ClaudeCode).await;
    let factory = s.get_factory(&unit.factory_id).await.unwrap().unwrap();
    let second = Line {
        automation_id: id("line"),
        name: "Reviewer".into(),
        ..factory.lines[0].clone()
    };
    let lines = [factory.lines[0].clone(), second.clone()];
    s.revise_factory(&unit.factory_id, "F", &[], &[], &lines, Utc::now())
        .await
        .unwrap();
    let run = claim(&s, &unit).await.unwrap();
    assert!(s.set_paused(&unit.id, true).await.unwrap());

    let next = s
        .finish_run(
            &run.id,
            &ended(
                &run,
                RunStatus::Succeeded,
                "",
                Then::Run(second.automation_id.clone()),
            ),
        )
        .await
        .unwrap()
        .unwrap();

    assert!(next.paused);
    assert!(s.list_runs(&unit.id).await.unwrap()[1].paused);
}

#[tokio::test]
async fn listed_runs_do_not_carry_what_they_were_given() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::ClaudeCode).await;
    let run = claim(&s, &unit).await.unwrap();
    let given = Given {
        answer: "Plan".into(),
        changes: "eA==".into(),
        ..Given::default()
    };
    s.keep_given(&run.id, &given).await.unwrap();

    assert_eq!(
        s.list_runs(&unit.id).await.unwrap()[0].given,
        Given::default()
    );
}

#[tokio::test]
async fn a_unit_not_in_progress_is_not_cancelled_nor_its_run_paused() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::ClaudeCode).await;
    failed(&s, &unit).await;
    let records = s.list_journal(&unit.id).await.unwrap().len();

    assert!(!s.set_paused(&unit.id, true).await.unwrap());
    let outcome = s.cancel_unit(&unit.id, "ana").await.unwrap();

    assert!(!matches!(outcome, Move::Moved(_)));
    assert_eq!(s.list_journal(&unit.id).await.unwrap().len(), records);
}

#[tokio::test]
async fn a_cancel_is_recorded_once_with_who_did_it() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::ClaudeCode).await;

    let (one, two) = tokio::join!(
        s.cancel_unit(&unit.id, "ana"),
        s.cancel_unit(&unit.id, "bob")
    );

    let moved = [one.unwrap(), two.unwrap()]
        .iter()
        .filter(|outcome| matches!(outcome, Move::Moved(_)))
        .count();
    assert_eq!(moved, 1);
    let journal = s.list_journal(&unit.id).await.unwrap();
    let cancels: Vec<_> = journal.iter().filter(|r| r.text == "Cancelled").collect();
    assert_eq!(cancels.len(), 1);
    assert_eq!(cancels[0].kind, RecordKind::State);
    assert!(["ana", "bob"].contains(&cancels[0].actor.as_str()));
}

#[tokio::test]
async fn a_run_is_replayed_once_and_only_on_a_line_that_is_still_there() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = arrived(&s, Harness::ClaudeCode).await;
    let run = failed(&s, &unit).await;

    let (one, two) = tokio::join!(
        s.replay_unit(&unit.id, "ana", &run.id),
        s.replay_unit(&unit.id, "ana", &run.id)
    );
    let moved = [one.unwrap(), two.unwrap()]
        .iter()
        .filter(|outcome| matches!(outcome, Move::Moved(_)))
        .count();
    assert_eq!(moved, 1);

    failed(&s, &unit).await;
    s.take_unit(&unit.id, "ana").await.unwrap();
    s.revise_factory(&unit.factory_id, "F", &[], &[], &[], Utc::now())
        .await
        .unwrap();

    let gone = s.replay_unit(&unit.id, "ana", &run.id).await.unwrap();

    assert!(!matches!(gone, Move::Moved(_)));
}
