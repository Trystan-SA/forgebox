//! The engine on PostgreSQL: a task goes from `pending` through the journal to
//! `completed`, and a task whose worker disappeared is resumed by another one.
//!
//! Run with `FORGEBOX_TEST_DATABASE_URL=postgres://... cargo test -p
//! fb-engine --features integration`. Not run yet (no database in the
//! environment that wrote them), only compiled.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use fb_engine::{Config, Engine, Sandbox, SandboxError, Settings, TaskOptions};
use fb_permissions::Checker;
use fb_plugins::Registry;
use fb_sdk::{
    CompletionRequest, CompletionResponse, Model, Plugin, ProviderPlugin, StreamResponse,
    TaskRecord, TaskStatus, TaskStore, ToolCall, Usage,
};
use fb_storage::{JournalStore, PgStore, StepType, TaskQueue};
use fb_vm::{AllocRequest, ExecResult};
use serde_json::{Map, Value, json};
use uuid::Uuid;

/// Asks for one `bash` call, then answers "done".
struct Scripted;

#[async_trait]
impl Plugin for Scripted {
    fn name(&self) -> &str {
        "scripted"
    }
    fn version(&self) -> &str {
        "0.0.0"
    }
    async fn init(&self, _config: Map<String, Value>) -> fb_sdk::Result<()> {
        Ok(())
    }
    async fn shutdown(&self) -> fb_sdk::Result<()> {
        Ok(())
    }
}

#[async_trait]
impl ProviderPlugin for Scripted {
    fn models(&self) -> Vec<Model> {
        Vec::new()
    }
    async fn stream(&self, _req: &CompletionRequest) -> fb_sdk::Result<StreamResponse> {
        Err(fb_sdk::Error::other("unused"))
    }
    async fn complete(&self, req: &CompletionRequest) -> fb_sdk::Result<CompletionResponse> {
        let answered = req.messages.iter().any(|m| !m.tool_results.is_empty());
        let usage = Usage {
            input_tokens: 3,
            output_tokens: 2,
            total_tokens: 5,
        };
        Ok(if answered {
            CompletionResponse {
                content: "done".into(),
                stop_reason: "end_turn".into(),
                usage,
                ..CompletionResponse::default()
            }
        } else {
            CompletionResponse {
                content: "calling".into(),
                tool_calls: vec![ToolCall {
                    id: "c1".into(),
                    name: "bash".into(),
                    input: json!({"command": "true"}),
                }],
                stop_reason: "tool_use".into(),
                usage,
            }
        })
    }
}

struct EchoSandbox;

#[async_trait]
impl Sandbox for EchoSandbox {
    fn default_timeout(&self) -> Duration {
        Duration::from_secs(30)
    }
    async fn allocate(&self, _req: &AllocRequest) -> Result<String, SandboxError> {
        Ok("vm".into())
    }
    async fn execute(
        &self,
        _vm: &str,
        _tool: &str,
        _input: &[u8],
    ) -> Result<ExecResult, SandboxError> {
        Ok(ExecResult {
            content: "ok".into(),
            is_error: false,
            duration_ms: 1,
        })
    }
    async fn release(&self, _vm: &str) {}
}

struct NullAudit;

#[async_trait]
impl fb_sdk::AuditStore for NullAudit {
    async fn log_audit_entry(&self, _e: &fb_sdk::AuditEntry) -> fb_sdk::Result<()> {
        Ok(())
    }
    async fn list_audit_entries(
        &self,
        _f: &fb_sdk::AuditFilter,
    ) -> fb_sdk::Result<Vec<fb_sdk::AuditEntry>> {
        Ok(Vec::new())
    }
}

async fn store() -> PgStore {
    let dsn = std::env::var("FORGEBOX_TEST_DATABASE_URL")
        .expect("FORGEBOX_TEST_DATABASE_URL must point at a PostgreSQL with pgvector");
    PgStore::connect(&dsn).await.expect("connect and migrate")
}

fn engine(pg: &PgStore, worker: &str) -> Engine {
    let registry = Arc::new(Registry::new());
    registry.register_provider(Arc::new(Scripted));
    Engine::new(Config {
        worker_id: worker.to_owned(),
        queue: Arc::new(pg.clone()),
        journal: Arc::new(pg.clone()),
        registry,
        sandbox: Arc::new(EchoSandbox),
        permissions: Arc::new(Checker::new(
            fb_config::Auth::default(),
            Arc::new(NullAudit),
        )),
        task_tokens: None,
        api_base_url: String::new(),
        approvals: None,
        settings: Settings {
            heartbeat_interval: Duration::from_millis(50),
            stale_after: Duration::from_millis(200),
            ..Settings::default()
        },
    })
}

async fn pending(pg: &PgStore) -> String {
    let id = format!("task-{}", Uuid::new_v4());
    pg.create_task(&TaskRecord {
        id: id.clone(),
        status: TaskStatus::Pending,
        prompt: "hello".into(),
        provider: "scripted".into(),
        model: "m".into(),
        user_id: "u-1".into(),
        created_at: Utc::now(),
        ..TaskRecord::default()
    })
    .await
    .unwrap();
    id
}

#[tokio::test]
async fn a_task_runs_to_completion_and_leaves_its_journal() {
    let pg = store().await;
    let id = pending(&pg).await;
    let report = engine(&pg, "w-1")
        .run_task(&id, &TaskOptions::default())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(report.status, TaskStatus::Completed);
    assert_eq!(report.output, "done");
    assert_eq!(report.tool_uses, 1);

    let task = pg.get_task(&id).await.unwrap();
    assert_eq!(task.status, TaskStatus::Completed);
    assert_eq!(task.result, "done");
    assert_eq!((task.tokens_in, task.tokens_out), (6, 4));

    let steps = pg.list_steps(&id).await.unwrap();
    let kinds: Vec<_> = steps.iter().map(|s| s.step.step_type).collect();
    assert_eq!(
        kinds,
        [
            StepType::Control,
            StepType::LlmResponse,
            StepType::PermissionDecision,
            StepType::ToolCall,
            StepType::ToolCall,
            StepType::LlmResponse,
        ]
    );
}

#[tokio::test]
async fn a_lost_worker_is_detected_and_its_task_resumed_elsewhere() {
    let pg = store().await;
    let id = pending(&pg).await;
    // Worker A claims, writes its start, and dies without a trace.
    let claimed = pg.claim(&id, "w-dead").await.unwrap().unwrap();
    assert_eq!(claimed.id, id);
    tokio::time::sleep(Duration::from_millis(400)).await;

    let b = engine(&pg, "w-live");
    let lost = b.interrupt_lost().await.unwrap();
    assert!(lost.contains(&id));
    let report = b
        .run_task(&id, &TaskOptions::default())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(report.status, TaskStatus::Completed);

    let steps = pg.list_steps(&id).await.unwrap();
    assert_eq!(
        steps[0].step.output.as_ref().unwrap()["cause"],
        "worker_lost"
    );
    assert_eq!(steps[1].step.output.as_ref().unwrap()["event"], "resume");
}
