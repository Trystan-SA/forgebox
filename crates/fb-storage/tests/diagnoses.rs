#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{SubsecRound, Utc};
use fb_storage::{
    Advice, AdviceTarget, Analysis, Axis, Diagnoses, Diagnosis, DiagnosisEnd, DiagnosisStatus,
    PgStore, Place, Project, ProjectStore, Unit, UnitStore, Usage,
};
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

async fn unit(s: &PgStore) -> String {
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
    let unit = Unit {
        id: id("unit"),
        project_id,
        title: "T".into(),
        request: "R".into(),
        branch: String::new(),
        place: Place::Workbench,
        holder: "ana".into(),
        factory_id: String::new(),
        line_id: String::new(),
        node_id: String::new(),
        state: None,
        reason: String::new(),
        created_by: "ana".into(),
        created_at: now,
        updated_at: now,
    };
    s.create_unit(&unit).await.unwrap();
    unit.id
}

fn asked(unit_id: &str) -> Diagnosis {
    let mut diagnosis = Diagnosis::asked(unit_id, "claude", "", "ana");
    diagnosis.created_at = diagnosis.created_at.trunc_subsecs(6);
    diagnosis
}

async fn drain(s: &PgStore) {
    while let Some(d) = s.claim_diagnosis().await.unwrap() {
        s.end_diagnosis(&d.id, &failed("drained")).await.unwrap();
    }
}

fn failed(why: &str) -> DiagnosisEnd {
    DiagnosisEnd {
        outcome: Err(why.into()),
        usage: Usage::default(),
        cost_usd: None,
    }
}

fn succeeded() -> DiagnosisEnd {
    DiagnosisEnd {
        outcome: Ok(Analysis {
            summary: "Went well".into(),
            advice: vec![Advice {
                axis: Axis::HumanIntervention,
                target: AdviceTarget::Request,
                subject: "Coder".into(),
                title: "Say what done means".into(),
                evidence: "Two relaunches".into(),
                action: "Add acceptance criteria".into(),
            }],
        }),
        usage: Usage {
            input_tokens: 1,
            cache_read_tokens: 2,
            cache_write_tokens: 3,
            output_tokens: 4,
        },
        cost_usd: Some(0.25),
    }
}

#[tokio::test]
async fn a_diagnosis_is_asked_claimed_ended_and_read_back() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    drain(&s).await;
    let unit = unit(&s).await;
    let diagnosis = asked(&unit);

    assert!(s.open_diagnosis(&diagnosis).await.unwrap());
    assert_eq!(s.list_diagnoses(&unit).await.unwrap(), [diagnosis.clone()]);
    assert_eq!(s.claim_diagnosis().await.unwrap().unwrap().id, diagnosis.id);
    assert!(s.claim_diagnosis().await.unwrap().is_none());

    s.end_diagnosis(&diagnosis.id, &succeeded()).await.unwrap();
    s.end_diagnosis(&diagnosis.id, &failed("too late"))
        .await
        .unwrap();

    let read = s.list_diagnoses(&unit).await.unwrap().remove(0);
    assert_eq!(read.status, DiagnosisStatus::Succeeded);
    assert_eq!(read.summary, "Went well");
    assert_eq!(read.advice[0].axis, Axis::HumanIntervention);
    assert_eq!(read.usage.output_tokens, 4);
    assert_eq!(read.cost_usd, Some(0.25));
    assert_eq!(read.error, "");
    assert!(read.ended_at.is_some());
}

#[tokio::test]
async fn a_unit_has_one_running_diagnosis_even_when_two_ask_at_once() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    let unit = unit(&s).await;
    let (first, second) = (asked(&unit), asked(&unit));

    let (a, b) = tokio::join!(s.open_diagnosis(&first), s.open_diagnosis(&second));

    assert_ne!(a.unwrap(), b.unwrap());
    let listed = s.list_diagnoses(&unit).await.unwrap();
    assert_eq!(listed.len(), 1);

    s.end_diagnosis(&listed[0].id, &failed("boom"))
        .await
        .unwrap();
    let again = asked(&unit);
    assert!(s.open_diagnosis(&again).await.unwrap());
    let listed = s.list_diagnoses(&unit).await.unwrap();
    assert_eq!(listed[0].id, again.id);
    assert_eq!(listed[1].status, DiagnosisStatus::Failed);
    assert_eq!(listed[1].error, "boom");
}

#[tokio::test]
async fn a_diagnosis_taken_and_never_ended_is_lost_and_a_waiting_one_is_not() {
    let _claims = CLAIMS.lock().await;
    let s = store().await;
    drain(&s).await;
    let (taken, waiting) = (unit(&s).await, unit(&s).await);
    assert!(s.open_diagnosis(&asked(&taken)).await.unwrap());
    s.claim_diagnosis().await.unwrap().unwrap();
    assert!(s.open_diagnosis(&asked(&waiting)).await.unwrap());

    assert_eq!(s.lose_diagnoses(3600, "lost").await.unwrap(), 0);
    assert!(s.lose_diagnoses(0, "lost").await.unwrap() >= 1);

    let lost = s.list_diagnoses(&taken).await.unwrap().remove(0);
    assert_eq!(lost.status, DiagnosisStatus::Failed);
    assert_eq!(lost.error, "lost");
    let still = s.list_diagnoses(&waiting).await.unwrap().remove(0);
    assert_eq!(still.status, DiagnosisStatus::Running);
    drain(&s).await;
}
