//! Queue, claim, journal and approval tests against a live PostgreSQL.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use chrono::{DateTime, SubsecRound, Utc};
use fb_sdk::{TaskRecord, TaskStatus, TaskStore};
use fb_storage::{
    ApprovalStatus, ApprovalStore, CAUSE_WORKER_LOST, Error, Finish, JournalStore, NewApproval,
    NewStep, PgStore, StepStatus, StepType, TaskQueue,
};
use serde_json::json;
use tokio::sync::Mutex;
use uuid::Uuid;

static SWEEP: Mutex<()> = Mutex::const_new(());

const STALE_AFTER: Duration = Duration::from_secs(30 * 60);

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

async fn pending_task(s: &PgStore) -> String {
    let task_id = id("task");
    s.create_task(&TaskRecord {
        id: task_id.clone(),
        status: TaskStatus::Pending,
        prompt: "p".into(),
        provider: "fake".into(),
        model: "m".into(),
        user_id: "u".into(),
        created_at: now(),
        ..TaskRecord::default()
    })
    .await
    .unwrap();
    task_id
}

async fn age_heartbeat(s: &PgStore, task_id: &str) {
    let aged =
        sqlx::query("UPDATE tasks SET heartbeat_at = NOW() - INTERVAL '1 hour' WHERE id = $1")
            .bind(task_id)
            .execute(s.pool())
            .await
            .unwrap();
    assert_eq!(aged.rows_affected(), 1);
}

fn step(task_id: &str, worker: &str, ty: StepType, status: StepStatus) -> NewStep {
    NewStep {
        task_id: task_id.to_owned(),
        step_type: ty,
        status,
        parent_position: None,
        started_position: None,
        triggered_by: "test".into(),
        worker_id: worker.to_owned(),
        started_at: now(),
        ended_at: None,
        input: json!({"k": "v"}),
        output: None,
        tokens_in: 0,
        tokens_out: 0,
        cost: 0.0,
    }
}

#[tokio::test]
async fn only_one_worker_wins_a_claim() {
    let s = store().await;
    let task_id = pending_task(&s).await;
    let claims = (0..6).map(|i| {
        let (s, task_id) = (s.clone(), task_id.clone());
        tokio::spawn(async move { s.claim(&task_id, &format!("w-{i}")).await.unwrap() })
    });
    let mut winners = 0;
    for claim in claims {
        if let Some(task) = claim.await.unwrap() {
            winners += 1;
            assert_eq!(task.id, task_id);
            assert_eq!(task.status, TaskStatus::Running);
            assert_eq!(task.prompt, "p");
        }
    }
    assert_eq!(winners, 1);
    assert_eq!(
        s.get_task(&task_id).await.unwrap().status,
        TaskStatus::Running
    );
    assert!(s.claim(&task_id, "late").await.unwrap().is_none());
    assert!(s.claim("missing", "w").await.unwrap().is_none());
}

#[tokio::test]
async fn heartbeat_and_journal_are_fenced_by_the_claim() {
    let s = store().await;
    let task_id = pending_task(&s).await;
    // Not claimed yet: nothing can be written.
    let err = s
        .append_step(&step(
            &task_id,
            "w-1",
            StepType::Control,
            StepStatus::Finished,
        ))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::NotClaimed { .. }), "{err}");

    s.claim(&task_id, "w-1").await.unwrap().unwrap();
    assert!(s.heartbeat(&task_id, "w-1").await.unwrap());
    assert!(!s.heartbeat(&task_id, "w-2").await.unwrap());

    let mut first = step(&task_id, "w-1", StepType::LlmResponse, StepStatus::Finished);
    first.ended_at = Some(now());
    first.output = Some(json!({"content": "hi"}));
    first.tokens_in = 7;
    first.tokens_out = 3;
    first.cost = 0.25;
    assert_eq!(s.append_step(&first).await.unwrap(), 1);
    let mut started = step(&task_id, "w-1", StepType::ToolCall, StepStatus::Started);
    started.parent_position = Some(1);
    assert_eq!(s.append_step(&started).await.unwrap(), 2);
    let mut finished = step(&task_id, "w-1", StepType::ToolCall, StepStatus::Finished);
    finished.started_position = Some(2);
    finished.output = Some(json!({"content": "ok"}));
    assert_eq!(s.append_step(&finished).await.unwrap(), 3);

    let err = s
        .append_step(&step(
            &task_id,
            "w-2",
            StepType::Control,
            StepStatus::Finished,
        ))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::NotClaimed { .. }), "{err}");

    let steps = s.list_steps(&task_id).await.unwrap();
    assert_eq!(steps.len(), 3);
    assert_eq!(
        steps.iter().map(|r| r.position).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert_eq!(steps[0].step, first);
    assert_eq!(steps[1].step, started);
    assert_eq!(steps[2].step, finished);
}

#[tokio::test]
async fn finish_derives_the_totals_from_the_steps() {
    let s = store().await;
    let task_id = pending_task(&s).await;
    s.claim(&task_id, "w-1").await.unwrap().unwrap();
    for (tin, tout, cost) in [(5, 2, 0.5), (4, 1, 0.25)] {
        let mut llm = step(&task_id, "w-1", StepType::LlmResponse, StepStatus::Finished);
        llm.tokens_in = tin;
        llm.tokens_out = tout;
        llm.cost = cost;
        s.append_step(&llm).await.unwrap();
    }
    let outcome = Finish {
        status: TaskStatus::Completed,
        result: "done".into(),
        error: String::new(),
    };
    assert!(!s.finish(&task_id, "w-2", &outcome).await.unwrap());
    assert!(s.finish(&task_id, "w-1", &outcome).await.unwrap());
    let task = s.get_task(&task_id).await.unwrap();
    assert_eq!(task.status, TaskStatus::Completed);
    assert_eq!(task.result, "done");
    assert_eq!((task.tokens_in, task.tokens_out), (9, 3));
    assert!((task.cost - 0.75).abs() < f64::EPSILON);
    // A finished task cannot be written to nor claimed again.
    assert!(!s.finish(&task_id, "w-1", &outcome).await.unwrap());
    assert!(s.claim(&task_id, "w-3").await.unwrap().is_none());
}

#[tokio::test]
async fn a_lost_worker_is_interrupted_and_its_task_claimable_again() {
    let _alone = SWEEP.lock().await;
    let s = store().await;
    let task_id = pending_task(&s).await;
    s.claim(&task_id, "w-1").await.unwrap().unwrap();
    s.append_step(&step(
        &task_id,
        "w-1",
        StepType::Control,
        StepStatus::Finished,
    ))
    .await
    .unwrap();

    s.heartbeat(&task_id, "w-1").await.unwrap();
    let none = s
        .interrupt_lost(STALE_AFTER, "w-2", &json!({}))
        .await
        .unwrap();
    assert!(!none.contains(&task_id));

    age_heartbeat(&s, &task_id).await;
    let control = json!({"event": "interruption", "cause": CAUSE_WORKER_LOST, "reason": "test"});
    let lost = s
        .interrupt_lost(STALE_AFTER, "w-2", &control)
        .await
        .unwrap();
    assert!(lost.contains(&task_id));
    assert_eq!(
        s.get_task(&task_id).await.unwrap().status,
        TaskStatus::Interrupted
    );
    // The old worker is fenced out.
    assert!(!s.heartbeat(&task_id, "w-1").await.unwrap());
    assert!(
        s.append_step(&step(
            &task_id,
            "w-1",
            StepType::Control,
            StepStatus::Finished
        ))
        .await
        .is_err()
    );
    let steps = s.list_steps(&task_id).await.unwrap();
    let last = steps.last().unwrap();
    assert_eq!(last.step.step_type, StepType::Control);
    assert_eq!(last.step.worker_id, "w-2");
    assert_eq!(
        last.step.output.as_ref().unwrap()["cause"],
        CAUSE_WORKER_LOST
    );
    let again = s
        .interrupt_lost(STALE_AFTER, "w-3", &control)
        .await
        .unwrap();
    assert!(!again.contains(&task_id));

    // Resumable: claimed again by any worker, journal intact.
    let resumed = s.claim(&task_id, "w-3").await.unwrap().unwrap();
    assert_eq!(resumed.id, task_id);
    assert_eq!(s.list_steps(&task_id).await.unwrap().len(), steps.len());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sweep_and_a_late_step_never_collide() {
    let _alone = SWEEP.lock().await;
    let s = store().await;
    let control = json!({"event": "interruption", "cause": CAUSE_WORKER_LOST, "reason": "test"});
    for round in 0..40 {
        let task_id = pending_task(&s).await;
        s.claim(&task_id, "w-1").await.unwrap().unwrap();
        age_heartbeat(&s, &task_id).await;

        let late = {
            let (s, task_id) = (s.clone(), task_id.clone());
            tokio::spawn(async move {
                let mut written = 0;
                loop {
                    let late_step = step(&task_id, "w-1", StepType::Control, StepStatus::Finished);
                    match s.append_step(&late_step).await {
                        Ok(_) => written += 1,
                        Err(Error::NotClaimed { .. }) => return written,
                        Err(other) => panic!("round {round}: late step: {other}"),
                    }
                }
            })
        };
        let lost = s
            .interrupt_lost(STALE_AFTER, "w-2", &control)
            .await
            .unwrap_or_else(|err| panic!("round {round}: sweep: {err}"));
        assert!(lost.contains(&task_id), "round {round}");
        let written = late.await.unwrap();

        let steps = s.list_steps(&task_id).await.unwrap();
        let positions: Vec<i64> = steps.iter().map(|s| s.position).collect();
        let expected: Vec<i64> = (1..=written + 1).collect();
        assert_eq!(positions, expected, "round {round}");
        assert_eq!(steps.last().unwrap().step.worker_id, "w-2", "round {round}");
    }
}

#[tokio::test]
async fn a_run_stopped_on_purpose_is_not_claimable() {
    let s = store().await;
    let task_id = pending_task(&s).await;
    s.claim(&task_id, "w-1").await.unwrap().unwrap();
    let mut cut = step(&task_id, "w-1", StepType::Control, StepStatus::Finished);
    cut.output = Some(json!({"event": "interruption", "cause": "orchestrator", "reason": "x"}));
    s.append_step(&cut).await.unwrap();
    let outcome = Finish {
        status: TaskStatus::Interrupted,
        result: String::new(),
        error: "iteration limit".into(),
    };
    assert!(s.finish(&task_id, "w-1", &outcome).await.unwrap());
    let task = s.get_task(&task_id).await.unwrap();
    assert_eq!(task.status, TaskStatus::Interrupted);
    assert!(task.error.contains("iteration limit"));
    assert!(s.claim(&task_id, "w-2").await.unwrap().is_none());
}

#[tokio::test]
async fn claim_next_takes_a_pending_task() {
    let s = store().await;
    pending_task(&s).await;
    let claimed = s.claim_next("w-next").await.unwrap().unwrap();
    assert_eq!(claimed.status, TaskStatus::Running);
}

#[tokio::test]
async fn approvals_first_answer_wins() {
    let s = store().await;
    let approval = NewApproval {
        id: id("appr"),
        task_id: id("task"),
        tool_call_id: "c1".into(),
        tool: "bash".into(),
    };
    s.create_approval(&approval).await.unwrap();
    let got = s.get_approval(&approval.id).await.unwrap().unwrap();
    assert_eq!(got.status, ApprovalStatus::Pending);
    assert_eq!(got.resolved_by, None);

    assert!(
        s.resolve_approval(&approval.id, true, "alice")
            .await
            .unwrap()
    );
    assert!(
        !s.resolve_approval(&approval.id, false, "bob")
            .await
            .unwrap()
    );
    assert!(!s.cancel_approval(&approval.id).await.unwrap());
    let got = s.get_approval(&approval.id).await.unwrap().unwrap();
    assert_eq!(got.status, ApprovalStatus::Approved);
    assert_eq!(got.resolved_by.as_deref(), Some("alice"));

    assert!(s.get_approval("missing").await.unwrap().is_none());
    assert!(!s.resolve_approval("missing", true, "x").await.unwrap());
}

#[tokio::test]
async fn a_canceled_approval_cannot_be_answered() {
    let s = store().await;
    let approval = NewApproval {
        id: id("appr"),
        task_id: id("task"),
        tool_call_id: "c1".into(),
        tool: "bash".into(),
    };
    s.create_approval(&approval).await.unwrap();
    assert!(s.cancel_approval(&approval.id).await.unwrap());
    assert!(
        !s.resolve_approval(&approval.id, true, "alice")
            .await
            .unwrap()
    );
    assert_eq!(
        s.get_approval(&approval.id).await.unwrap().unwrap().status,
        ApprovalStatus::Canceled
    );
}
