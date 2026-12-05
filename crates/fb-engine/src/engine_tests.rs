//! Tests of the engine (port of `internal/engine/integration_management_test.go`
//! and new tests for the journal, the claim and the resume).
//!
//! Providers, tools and the journal are small fakes with behaviour; the
//! queue, the sandbox and the task tokens are `mockall` mocks. PostgreSQL is
//! not involved (see `tests/integration.rs`).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use fb_permissions::{Checker, Policy};
use fb_plugins::Registry;
use fb_sdk::{
    AuditEntry, AuditFilter, AuditStore, CompletionRequest, CompletionResponse, Model, Plugin,
    ProviderPlugin, StreamResponse, TaskRecord, TaskStatus, ToolCall, ToolExecResult, ToolPlugin,
    ToolSchema, Usage,
};
use fb_storage::{
    CAUSE_WORKER_LOST, Finish, JournalStore, MockTaskQueue, NewStep, StepRecord, StepStatus,
    StepType,
};
use fb_vm::{AllocRequest, ExecResult};
use serde_json::{Map, Value, json};
use tokio::sync::mpsc;

use crate::approvals::testing::MemApprovals;
use crate::engine::{Config, Engine, Settings, TaskOptions};
use crate::error::Error;
use crate::events::{Event, EventType};
use crate::ports::{MockSandbox, MockTaskTokens, SandboxError};
use crate::{Approvals, RunReport};

// ---- fakes ---------------------------------------------------------------

type Reply = std::result::Result<CompletionResponse, String>;

#[derive(Default)]
struct FakeProvider {
    script: Mutex<VecDeque<Reply>>,
    repeat: Mutex<Option<CompletionResponse>>,
    requests: Mutex<Vec<CompletionRequest>>,
    hang: bool,
}

impl FakeProvider {
    fn scripted(replies: Vec<Reply>) -> Arc<Self> {
        Arc::new(Self {
            script: Mutex::new(replies.into()),
            ..Self::default()
        })
    }

    fn calls(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    fn request(&self, n: usize) -> CompletionRequest {
        self.requests.lock().unwrap()[n].clone()
    }
}

#[async_trait]
impl Plugin for FakeProvider {
    fn name(&self) -> &str {
        "fake"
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
impl ProviderPlugin for FakeProvider {
    fn models(&self) -> Vec<Model> {
        vec![Model {
            id: "m1".into(),
            name: "fake-model".into(),
            supports_tools: true,
            ..Model::default()
        }]
    }

    async fn stream(&self, _req: &CompletionRequest) -> fb_sdk::Result<StreamResponse> {
        Err(fb_sdk::Error::other("the engine uses complete"))
    }

    async fn complete(&self, req: &CompletionRequest) -> fb_sdk::Result<CompletionResponse> {
        self.requests.lock().unwrap().push(req.clone());
        if self.hang {
            std::future::pending::<()>().await;
        }
        let next = self.script.lock().unwrap().pop_front();
        match next {
            Some(Ok(resp)) => Ok(resp),
            Some(Err(message)) => Err(fb_sdk::Error::other(message)),
            None => self
                .repeat
                .lock()
                .unwrap()
                .clone()
                .ok_or_else(|| fb_sdk::Error::other("script exhausted")),
        }
    }
}

struct FakeTool {
    name: &'static str,
    destructive: bool,
}

#[async_trait]
impl Plugin for FakeTool {
    fn name(&self) -> &str {
        self.name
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
impl ToolPlugin for FakeTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: self.name.into(),
            description: "test tool".into(),
            input_schema: Map::new(),
        }
    }
    async fn execute(&self, _input: &Value) -> fb_sdk::Result<ToolExecResult> {
        Ok(ToolExecResult {
            content: "should not run gateway-side".into(),
            ..ToolExecResult::default()
        })
    }
    fn is_read_only(&self, _input: &Value) -> bool {
        false
    }
    fn is_destructive(&self, _input: &Value) -> bool {
        self.destructive
    }
}

struct NullAudit;

#[async_trait]
impl AuditStore for NullAudit {
    async fn log_audit_entry(&self, _entry: &AuditEntry) -> fb_sdk::Result<()> {
        Ok(())
    }
    async fn list_audit_entries(&self, _filter: &AuditFilter) -> fb_sdk::Result<Vec<AuditEntry>> {
        Ok(Vec::new())
    }
}

/// In-memory journal with the fence of the PostgreSQL one.
#[derive(Default)]
struct MemJournal {
    steps: Mutex<Vec<StepRecord>>,
    /// Fail every append after this many rows.
    fail_after: Mutex<Option<usize>>,
    /// Behave as if the claim was taken over.
    not_claimed: Mutex<bool>,
}

impl MemJournal {
    fn with(steps: Vec<NewStep>) -> Arc<Self> {
        let journal = Self::default();
        *journal.steps.lock().unwrap() = steps
            .into_iter()
            .enumerate()
            .map(|(i, step)| StepRecord {
                position: i64::try_from(i).unwrap() + 1,
                step,
            })
            .collect();
        Arc::new(journal)
    }

    fn all(&self) -> Vec<StepRecord> {
        self.steps.lock().unwrap().clone()
    }

    /// `type/status` of each row, for ordering assertions.
    fn shape(&self) -> Vec<String> {
        self.all()
            .iter()
            .map(|r| format!("{}/{}", r.step.step_type.as_str(), r.step.status.as_str()))
            .collect()
    }

    fn of_type(&self, ty: StepType) -> Vec<StepRecord> {
        self.all()
            .into_iter()
            .filter(|r| r.step.step_type == ty)
            .collect()
    }
}

#[async_trait]
impl JournalStore for MemJournal {
    async fn append_step(&self, step: &NewStep) -> fb_storage::Result<i64> {
        if *self.not_claimed.lock().unwrap() {
            return Err(fb_storage::Error::NotClaimed {
                task_id: step.task_id.clone(),
                worker_id: step.worker_id.clone(),
            });
        }
        let mut steps = self.steps.lock().unwrap();
        if let Some(limit) = *self.fail_after.lock().unwrap()
            && steps.len() >= limit
        {
            return Err(fb_storage::Error::Query {
                context: "append step",
                source: sqlx_unavailable(),
            });
        }
        let position = i64::try_from(steps.len()).unwrap() + 1;
        steps.push(StepRecord {
            position,
            step: step.clone(),
        });
        Ok(position)
    }

    async fn list_steps(&self, _task_id: &str) -> fb_storage::Result<Vec<StepRecord>> {
        Ok(self.all())
    }
}

/// A driver error without a database.
fn sqlx_unavailable() -> sqlx::Error {
    sqlx::Error::PoolTimedOut
}

// ---- journal builders (rows written by an earlier worker) -----------------

fn row(ty: StepType, status: StepStatus, input: Value, output: Option<Value>) -> NewStep {
    NewStep {
        task_id: "t-1".into(),
        step_type: ty,
        status,
        parent_position: None,
        started_position: None,
        triggered_by: "worker:old".into(),
        worker_id: "old".into(),
        started_at: Utc::now(),
        ended_at: None,
        input,
        output,
        tokens_in: 0,
        tokens_out: 0,
        cost: 0.0,
    }
}

fn old_start() -> NewStep {
    row(
        StepType::Control,
        StepStatus::Finished,
        json!({}),
        Some(json!({"event": "start", "reason": "r"})),
    )
}

fn old_lost() -> NewStep {
    row(
        StepType::Control,
        StepStatus::Finished,
        json!({}),
        Some(json!({"event": "interruption", "cause": CAUSE_WORKER_LOST, "reason": "r"})),
    )
}

fn old_llm(content: &str, call: Option<(&str, &str)>) -> NewStep {
    let calls: Vec<Value> = call
        .iter()
        .map(|(id, name)| json!({"id": id, "name": name, "input": {}}))
        .collect();
    let mut step = row(
        StepType::LlmResponse,
        StepStatus::Finished,
        json!({}),
        Some(json!({"content": content, "tool_calls": calls, "stop_reason": "x"})),
    );
    step.tokens_in = 10;
    step.tokens_out = 5;
    step
}

fn old_tool(id: &str, name: &str, status: StepStatus, content: Option<&str>) -> NewStep {
    row(
        StepType::ToolCall,
        status,
        json!({"tool_call_id": id, "name": name, "input": {}}),
        content.map(|c| json!({"content": c, "is_error": false, "outcome": "executed"})),
    )
}

// ---- harness ---------------------------------------------------------------

fn tool_call_reply(content: &str, id: &str, name: &str) -> Reply {
    Ok(CompletionResponse {
        content: content.into(),
        tool_calls: vec![ToolCall {
            id: id.into(),
            name: name.into(),
            input: json!({}),
        }],
        stop_reason: "tool_use".into(),
        usage: Usage {
            input_tokens: 1,
            output_tokens: 1,
            total_tokens: 2,
        },
    })
}

fn text_reply(content: &str) -> Reply {
    Ok(CompletionResponse {
        content: content.into(),
        tool_calls: Vec::new(),
        stop_reason: "end_turn".into(),
        usage: Usage {
            input_tokens: 1,
            output_tokens: 1,
            total_tokens: 2,
        },
    })
}

fn task() -> TaskRecord {
    TaskRecord {
        id: "t-1".into(),
        status: TaskStatus::Running,
        prompt: "do something".into(),
        provider: "fake".into(),
        model: "m1".into(),
        user_id: "u-1".into(),
        ..TaskRecord::default()
    }
}

fn exec_ok(content: &str) -> ExecResult {
    ExecResult {
        content: content.into(),
        is_error: false,
        duration_ms: 3,
    }
}

type Built = (
    Engine,
    Arc<MemJournal>,
    Arc<FakeProvider>,
    Arc<Mutex<Vec<Finish>>>,
);

struct Harness {
    provider: Arc<FakeProvider>,
    journal: Arc<MemJournal>,
    finished: Arc<Mutex<Vec<Finish>>>,
    tools: Vec<FakeTool>,
    policies: Vec<Policy>,
    sandbox: MockSandbox,
    tokens: Option<MockTaskTokens>,
    approvals: Option<Approvals>,
    settings: Settings,
    heartbeat_ok: bool,
}

impl Harness {
    fn new(provider: Arc<FakeProvider>, journal: Arc<MemJournal>) -> Self {
        Self {
            provider,
            journal,
            finished: Arc::default(),
            tools: vec![FakeTool {
                name: "bash",
                destructive: false,
            }],
            policies: Vec::new(),
            sandbox: MockSandbox::new(),
            tokens: None,
            approvals: None,
            settings: Settings {
                heartbeat_interval: Duration::from_millis(5),
                stale_after: Duration::from_secs(1),
                approval_timeout: Duration::from_secs(5),
                max_iterations: 50,
            },
            heartbeat_ok: true,
        }
    }

    fn engine(mut self) -> Built {
        let registry = Arc::new(Registry::new());
        registry.register_provider(self.provider.clone());
        for tool in self.tools {
            registry.register_tool(Arc::new(tool));
        }
        let mut checker = Checker::new(fb_config::Auth::default(), Arc::new(NullAudit));
        checker.set_org_policies(self.policies);

        let mut queue = MockTaskQueue::new();
        let ok = self.heartbeat_ok;
        queue.expect_heartbeat().returning(move |_, _| Ok(ok));
        let finished = Arc::clone(&self.finished);
        queue.expect_finish().returning(move |_, _, outcome| {
            finished.lock().unwrap().push(outcome.clone());
            Ok(true)
        });

        self.sandbox
            .expect_default_timeout()
            .return_const(Duration::from_secs(300));
        let engine = Engine::new(Config {
            worker_id: "w-1".into(),
            queue: Arc::new(queue),
            journal: self.journal.clone(),
            registry,
            sandbox: Arc::new(self.sandbox),
            permissions: Arc::new(checker),
            task_tokens: self
                .tokens
                .map(|t| Arc::new(t) as Arc<dyn crate::TaskTokens>),
            api_base_url: "http://gateway:8420".into(),
            approvals: self.approvals,
            settings: self.settings,
        });
        (engine, self.journal, self.provider, self.finished)
    }
}

fn allow_alloc(sandbox: &mut MockSandbox) {
    sandbox
        .expect_allocate()
        .returning(|_| Ok("vm-1".to_owned()));
    sandbox.expect_release().times(1).returning(|_| ());
}

fn collect(mut rx: mpsc::Receiver<Event>) -> tokio::task::JoinHandle<Vec<Event>> {
    tokio::spawn(async move {
        let mut seen = Vec::new();
        while let Some(event) = rx.recv().await {
            seen.push(event);
        }
        seen
    })
}

fn types(events: &[Event]) -> Vec<EventType> {
    events.iter().map(|e| e.event_type).collect()
}

// ---- tests -------------------------------------------------------------------

#[tokio::test]
async fn plain_run_completes_and_is_journaled() {
    let provider = FakeProvider::scripted(vec![text_reply("done")]);
    let mut h = Harness::new(provider, Arc::default());
    allow_alloc(&mut h.sandbox);
    let (engine, journal, provider, finished) = h.engine();

    let report = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap();

    assert_eq!(report.status, TaskStatus::Completed);
    assert_eq!(report.output, "done");
    assert_eq!(report.tool_uses, 0);
    assert_eq!(report.cost.input_tokens, 1);
    assert_eq!(report.cost.output_tokens, 1);
    assert_eq!(
        journal.shape(),
        ["control/finished", "llm_response/finished"]
    );
    assert_eq!(provider.calls(), 1);
    let sent = provider.request(0);
    assert_eq!(sent.model, "m1");
    assert_eq!(sent.max_tokens, 4096);
    assert!(sent.system_prompt.starts_with("You are ForgeBox"));
    assert_eq!(sent.messages.len(), 1);
    assert_eq!(
        finished.lock().unwrap().as_slice(),
        [Finish {
            status: TaskStatus::Completed,
            result: "done".into(),
            error: String::new(),
        }]
    );
}

#[tokio::test]
async fn every_step_carries_its_attributes() {
    let provider = FakeProvider::scripted(vec![text_reply("done")]);
    let mut h = Harness::new(provider, Arc::default());
    allow_alloc(&mut h.sandbox);
    let (engine, journal, ..) = h.engine();
    engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap();

    let steps = journal.all();
    assert_eq!(steps[0].step.triggered_by, "worker:w-1");
    let llm = &steps[1];
    assert_eq!(llm.position, 2);
    assert_eq!(llm.step.worker_id, "w-1");
    assert_eq!(llm.step.triggered_by, "user:u-1");
    assert_eq!(llm.step.tokens_in, 1);
    assert_eq!(llm.step.input["model"], "m1");
    assert_eq!(llm.step.input["tools"], json!(["bash"]));
    assert_eq!(llm.step.input["history_through"], 1);
    assert!(llm.step.ended_at.is_some());
    assert!(llm.step.ended_at.unwrap() >= llm.step.started_at);
}

#[tokio::test]
async fn tool_call_is_written_around_its_execution() {
    let provider = FakeProvider::scripted(vec![
        tool_call_reply("calling tool", "c1", "bash"),
        text_reply("done"),
    ]);
    let mut h = Harness::new(provider, Arc::default());
    allow_alloc(&mut h.sandbox);
    h.sandbox
        .expect_execute()
        .times(1)
        .withf(|vm, tool, input| vm == "vm-1" && tool == "bash" && input == b"{}")
        .returning(|_, _, _| Ok(exec_ok("ok")));
    let (engine, journal, provider, _) = h.engine();
    let (tx, rx) = mpsc::channel(64);
    let events = collect(rx);
    let opts = TaskOptions {
        event_sink: Some(tx),
        ..TaskOptions::default()
    };

    let report = engine.run_claimed(task(), &opts).await.unwrap();
    drop(opts);

    assert_eq!(report.status, TaskStatus::Completed);
    assert_eq!(report.tool_uses, 1);
    assert_eq!(report.cost.input_tokens, 2);
    assert_eq!(
        journal.shape(),
        [
            "control/finished",
            "llm_response/finished",
            "permission_decision/finished",
            "tool_call/started",
            "tool_call/finished",
            "llm_response/finished",
        ]
    );
    let tool_rows = journal.of_type(StepType::ToolCall);
    assert_eq!(
        tool_rows[1].step.started_position,
        Some(tool_rows[0].position)
    );
    assert_eq!(
        tool_rows[1].step.output.as_ref().unwrap()["outcome"],
        "executed"
    );
    assert_eq!(tool_rows[1].step.output.as_ref().unwrap()["content"], "ok");
    let permission = &journal.of_type(StepType::PermissionDecision)[0].step;
    assert_eq!(permission.output.as_ref().unwrap()["allowed"], true);

    // The second request carries the tool result rebuilt from the journal.
    let second = provider.request(1);
    assert_eq!(second.messages.len(), 3);
    assert_eq!(second.messages[1].tool_calls[0].id, "c1");
    assert_eq!(second.messages[2].tool_results[0].content, "ok");

    let seen = events.await.unwrap();
    assert_eq!(
        types(&seen),
        [
            EventType::Text,
            EventType::ToolCall,
            EventType::ToolResult,
            EventType::Text
        ]
    );
}

/// Port of `TestDestructiveToolApprovalGate`.
#[tokio::test]
async fn destructive_tool_approval_gate() {
    for decision in [false, true] {
        let provider = FakeProvider::scripted(vec![
            tool_call_reply("calling tool", "tc-1", "fake_destructive"),
            text_reply("done"),
        ]);
        let store = Arc::new(MemApprovals::default());
        let approvals = Approvals::with_poll_interval(store.clone(), Duration::from_millis(1));
        let mut h = Harness::new(provider, Arc::default());
        h.tools = vec![FakeTool {
            name: "fake_destructive",
            destructive: true,
        }];
        h.approvals = Some(approvals.clone());
        allow_alloc(&mut h.sandbox);
        if decision {
            h.sandbox
                .expect_execute()
                .times(1)
                .returning(|_, _, _| Ok(exec_ok("unknown tool")));
        }
        let (engine, journal, provider, _) = h.engine();

        let (tx, mut rx) = mpsc::channel::<Event>(64);
        let answering = approvals.clone();
        let listener = tokio::spawn(async move {
            let mut seen = Vec::new();
            while let Some(event) = rx.recv().await {
                if event.event_type == EventType::ToolPendingApproval {
                    assert!(!event.approval_id.is_empty());
                    answering
                        .resolve(&event.approval_id, decision, "alice")
                        .await
                        .unwrap();
                }
                seen.push(event);
            }
            seen
        });
        let opts = TaskOptions {
            event_sink: Some(tx),
            ..TaskOptions::default()
        };

        let report =
            tokio::time::timeout(Duration::from_secs(10), engine.run_claimed(task(), &opts))
                .await
                .expect("run must finish after the decision")
                .unwrap();
        drop(opts);
        let seen = listener.await.unwrap();

        assert_eq!(report.output, "done", "decision={decision}");
        assert_eq!(provider.calls(), 2, "provider is called exactly twice");
        let pending = seen
            .iter()
            .find(|e| e.event_type == EventType::ToolPendingApproval)
            .unwrap();
        let resolved = seen
            .iter()
            .find(|e| e.event_type == EventType::ToolApprovalResolved)
            .unwrap();
        assert_eq!(resolved.approval_id, pending.approval_id);
        assert_eq!(resolved.approved, decision);

        let human = journal.of_type(StepType::HumanDecision);
        assert_eq!(human.len(), 1);
        let out = human[0].step.output.as_ref().unwrap();
        assert_eq!(out["approved"], decision);
        assert_eq!(out["decided_by"], "alice");
        assert_eq!(
            human[0].step.input["approval_id"],
            pending.approval_id.as_str()
        );

        let has_result_event = seen.iter().any(|e| e.event_type == EventType::ToolResult);
        if decision {
            assert_eq!(report.tool_uses, 1);
            assert!(has_result_event);
        } else {
            assert_eq!(report.tool_uses, 0, "deny must not count a tool use");
            assert!(!has_result_event, "deny emits no tool_result event");
            let declined = &provider.request(1).messages[2].tool_results[0];
            assert!(declined.is_error);
            assert_eq!(declined.content, "User declined to approve this action.");
            let tool = &journal.of_type(StepType::ToolCall);
            assert_eq!(tool.len(), 1, "a declined call is a single finished row");
            assert_eq!(tool[0].step.output.as_ref().unwrap()["outcome"], "declined");
        }
        assert_eq!(store.created()[0].tool, "fake_destructive");
        assert_eq!(store.created()[0].task_id, "t-1");
    }
}

#[tokio::test]
async fn approval_timeout_declines() {
    let provider = FakeProvider::scripted(vec![
        tool_call_reply("c", "tc-1", "fake_destructive"),
        text_reply("done"),
    ]);
    let store = Arc::new(MemApprovals::default());
    let mut h = Harness::new(provider, Arc::default());
    h.tools = vec![FakeTool {
        name: "fake_destructive",
        destructive: true,
    }];
    h.approvals = Some(Approvals::with_poll_interval(
        store,
        Duration::from_millis(1),
    ));
    h.settings.approval_timeout = Duration::from_millis(20);
    allow_alloc(&mut h.sandbox);
    let (engine, journal, ..) = h.engine();

    let report = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap();

    assert_eq!(report.status, TaskStatus::Completed);
    let out = journal.of_type(StepType::HumanDecision)[0]
        .step
        .output
        .clone()
        .unwrap();
    assert_eq!(out["approved"], false);
    assert_eq!(out["timed_out"], true);
    assert!(out["decided_by"].is_null());
}

#[tokio::test]
async fn destructive_tool_without_approvals_runs_like_go_cli_mode() {
    let provider = FakeProvider::scripted(vec![
        tool_call_reply("c", "tc-1", "fake_destructive"),
        text_reply("done"),
    ]);
    let mut h = Harness::new(provider, Arc::default());
    h.tools = vec![FakeTool {
        name: "fake_destructive",
        destructive: true,
    }];
    allow_alloc(&mut h.sandbox);
    h.sandbox
        .expect_execute()
        .times(1)
        .returning(|_, _, _| Ok(exec_ok("ran")));
    let (engine, journal, ..) = h.engine();
    let report = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap();
    assert_eq!(report.tool_uses, 1);
    assert!(journal.of_type(StepType::HumanDecision).is_empty());
}

#[tokio::test]
async fn permission_denied_skips_execution() {
    let provider = FakeProvider::scripted(vec![
        tool_call_reply("c", "tc-1", "bash"),
        text_reply("done"),
    ]);
    let mut h = Harness::new(provider, Arc::default());
    h.policies = vec![Policy {
        role: "*".into(),
        tool: "bash".into(),
        action: "deny".into(),
        reason: "bash is off".into(),
    }];
    allow_alloc(&mut h.sandbox); // execute has no expectation: a call panics
    let (engine, journal, provider, _) = h.engine();
    let (tx, rx) = mpsc::channel(64);
    let events = collect(rx);
    let opts = TaskOptions {
        event_sink: Some(tx),
        ..TaskOptions::default()
    };

    let report = engine.run_claimed(task(), &opts).await.unwrap();
    drop(opts);

    assert_eq!(report.status, TaskStatus::Completed);
    assert_eq!(report.tool_uses, 0);
    let permission = &journal.of_type(StepType::PermissionDecision)[0].step;
    assert_eq!(permission.output.as_ref().unwrap()["allowed"], false);
    assert_eq!(permission.output.as_ref().unwrap()["reason"], "bash is off");
    let denied = &provider.request(1).messages[2].tool_results[0];
    assert_eq!(denied.content, "Permission denied: bash is off");
    assert!(denied.is_error);
    assert_eq!(
        journal.of_type(StepType::ToolCall)[0]
            .step
            .output
            .as_ref()
            .unwrap()["outcome"],
        "permission_denied"
    );
    let seen = events.await.unwrap();
    assert!(!types(&seen).contains(&EventType::ToolResult));
}

#[tokio::test]
async fn sandbox_error_becomes_an_error_result() {
    let provider = FakeProvider::scripted(vec![
        tool_call_reply("c", "tc-1", "bash"),
        text_reply("done"),
    ]);
    let mut h = Harness::new(provider, Arc::default());
    allow_alloc(&mut h.sandbox);
    h.sandbox
        .expect_execute()
        .returning(|_, _, _| Err(SandboxError(Box::new(std::io::Error::other("boom")))));
    let (engine, journal, provider, _) = h.engine();
    let report = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap();

    assert_eq!(report.status, TaskStatus::Completed);
    assert_eq!(report.tool_uses, 0);
    let result = &provider.request(1).messages[2].tool_results[0];
    assert_eq!(result.content, "Execution error: boom");
    assert!(result.is_error);
    assert_eq!(
        journal.of_type(StepType::ToolCall)[1]
            .step
            .output
            .as_ref()
            .unwrap()["outcome"],
        "execution_error"
    );
}

#[tokio::test]
async fn provider_failure_fails_the_run() {
    let provider = FakeProvider::scripted(vec![Err("rate limited".into())]);
    let mut h = Harness::new(provider, Arc::default());
    allow_alloc(&mut h.sandbox);
    let (engine, journal, _, finished) = h.engine();
    let report = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap();

    assert_eq!(report.status, TaskStatus::Failed);
    assert!(
        report.error.starts_with("provider call: "),
        "{}",
        report.error
    );
    assert!(report.error.contains("rate limited"));
    assert_eq!(journal.shape(), ["control/finished"]);
    assert_eq!(finished.lock().unwrap()[0].status, TaskStatus::Failed);
}

#[tokio::test]
async fn unknown_provider_fails_before_a_vm_is_booted() {
    let provider = FakeProvider::scripted(vec![]);
    let h = Harness::new(provider, Arc::default());
    // No allocate/release expectation: touching the sandbox would panic.
    let (engine, ..) = h.engine();
    let mut missing = task();
    missing.provider = "nope".into();
    let report = engine
        .run_claimed(missing, &TaskOptions::default())
        .await
        .unwrap();
    assert_eq!(report.status, TaskStatus::Failed);
    assert!(report.error.contains("nope"), "{}", report.error);
}

#[tokio::test]
async fn vm_allocation_failure_fails_the_run_and_revokes_the_token() {
    let provider = FakeProvider::scripted(vec![]);
    let mut h = Harness::new(provider, Arc::default());
    h.sandbox
        .expect_allocate()
        .returning(|_| Err(SandboxError(Box::new(std::io::Error::other("no kvm")))));
    let mut tokens = MockTaskTokens::new();
    tokens
        .expect_issue()
        .returning(|_, _, _| Ok("fbtask_abc".to_owned()));
    tokens
        .expect_revoke()
        .times(1)
        .withf(|t| t == "fbtask_abc")
        .returning(|_| Ok(()));
    h.tokens = Some(tokens);
    let (engine, ..) = h.engine();
    let report = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap();
    assert_eq!(report.status, TaskStatus::Failed);
    assert!(
        report.error.starts_with("allocate VM: "),
        "{}",
        report.error
    );
}

#[tokio::test]
async fn token_ttl_env_and_control_plane_follow_the_go_engine() {
    let cases = [
        (
            "bash",
            false,
            Some(Duration::from_secs(42)),
            Duration::from_secs(42),
        ),
        ("list_agents", true, None, Duration::from_secs(300)),
    ];
    for (tool, control_plane, timeout, ttl) in cases {
        let provider = FakeProvider::scripted(vec![text_reply("done")]);
        let mut h = Harness::new(provider, Arc::default());
        h.tools = vec![FakeTool {
            name: tool,
            destructive: false,
        }];
        let mut tokens = MockTaskTokens::new();
        tokens
            .expect_issue()
            .times(1)
            .withf(move |user, task, got| user == "u-1" && task == "t-1" && *got == ttl)
            .returning(|_, _, _| Ok("fbtask_xyz".to_owned()));
        tokens
            .expect_revoke()
            .times(1)
            .withf(|t| t == "fbtask_xyz")
            .returning(|_| Ok(()));
        h.tokens = Some(tokens);
        h.sandbox
            .expect_allocate()
            .times(1)
            .withf(move |req: &AllocRequest| {
                req.control_plane_access == control_plane
                    && req.timeout == ttl
                    && req.memory_mb == 256
                    && req.vcpus == 2
                    && req.network_access
                    && req.env_vars.get("FORGEBOX_API_URL").map(String::as_str)
                        == Some("http://gateway:8420")
                    && req.env_vars.get("FORGEBOX_API_TOKEN").map(String::as_str)
                        == Some("fbtask_xyz")
            })
            .returning(|_| Ok("vm-1".to_owned()));
        h.sandbox.expect_release().times(1).returning(|_| ());
        let (engine, ..) = h.engine();
        let opts = TaskOptions {
            memory_mb: 256,
            vcpus: 2,
            timeout,
            network_access: true,
            event_sink: None,
        };
        let report = engine.run_claimed(task(), &opts).await.unwrap();
        assert_eq!(report.status, TaskStatus::Completed, "{tool}");
    }
}

#[tokio::test]
async fn token_issue_failure_fails_the_run() {
    let provider = FakeProvider::scripted(vec![]);
    let mut h = Harness::new(provider, Arc::default());
    let mut tokens = MockTaskTokens::new();
    tokens
        .expect_issue()
        .returning(|_, _, ttl| Err(fb_tasktoken::Error::TtlOutOfRange(ttl)));
    h.tokens = Some(tokens);
    let (engine, ..) = h.engine();
    let report = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap();
    assert_eq!(report.status, TaskStatus::Failed);
    assert!(
        report.error.starts_with("issue task token"),
        "{}",
        report.error
    );
}

#[tokio::test]
async fn iteration_limit_interrupts_instead_of_failing() {
    let provider = Arc::new(FakeProvider {
        repeat: Mutex::new(Some(match tool_call_reply("again", "c", "bash") {
            Ok(resp) => resp,
            Err(_) => unreachable!(),
        })),
        ..FakeProvider::default()
    });
    let mut h = Harness::new(provider, Arc::default());
    h.settings.max_iterations = 2;
    allow_alloc(&mut h.sandbox);
    h.sandbox
        .expect_execute()
        .times(2)
        .returning(|_, _, _| Ok(exec_ok("ok")));
    let (engine, journal, provider, finished) = h.engine();
    let report = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap();

    assert_eq!(report.status, TaskStatus::Interrupted);
    assert!(report.error.contains("iteration limit"));
    assert_eq!(provider.calls(), 2);
    let control = journal.of_type(StepType::Control);
    let last = control.last().unwrap();
    assert_eq!(last.step.output.as_ref().unwrap()["event"], "interruption");
    assert_eq!(last.step.output.as_ref().unwrap()["cause"], "orchestrator");
    assert_eq!(last.step.triggered_by, "engine");
    assert_eq!(finished.lock().unwrap()[0].status, TaskStatus::Interrupted);
}

#[tokio::test]
async fn resume_reexecutes_an_in_doubt_tool_that_is_not_destructive() {
    let journal = MemJournal::with(vec![
        old_start(),
        old_llm("calling", Some(("c1", "bash"))),
        old_tool("c1", "bash", StepStatus::Started, None),
        old_lost(),
    ]);
    let provider = FakeProvider::scripted(vec![text_reply("done")]);
    let mut h = Harness::new(provider, journal);
    allow_alloc(&mut h.sandbox);
    h.sandbox
        .expect_execute()
        .times(1)
        .returning(|_, _, _| Ok(exec_ok("second try")));
    let (engine, journal, provider, _) = h.engine();

    let report = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap();

    assert_eq!(report.status, TaskStatus::Completed);
    assert_eq!(report.tool_uses, 1);
    assert_eq!(report.cost.input_tokens, 11, "totals span both workers");
    let shape = journal.shape();
    assert_eq!(shape[4], "control/finished");
    let resume = &journal.all()[4].step;
    assert_eq!(resume.output.as_ref().unwrap()["event"], "resume");
    assert_eq!(resume.worker_id, "w-1");
    // No second permission check for the call that was already allowed, and
    // the old rows are untouched (append-only).
    assert!(journal.of_type(StepType::PermissionDecision).is_empty());
    assert_eq!(journal.all()[2].step.status, StepStatus::Started);
    assert_eq!(
        &shape[5..],
        [
            "tool_call/started",
            "tool_call/finished",
            "llm_response/finished"
        ]
    );
    assert_eq!(
        provider.request(0).messages[2].tool_results[0].content,
        "second try"
    );
    assert_eq!(provider.request(0).messages.len(), 3);
}

#[tokio::test]
async fn resume_does_not_rerun_a_destructive_in_doubt_tool_without_a_person() {
    let journal = MemJournal::with(vec![
        old_start(),
        old_llm("calling", Some(("c1", "fake_destructive"))),
        old_tool("c1", "fake_destructive", StepStatus::Started, None),
        old_lost(),
    ]);
    let provider = FakeProvider::scripted(vec![text_reply("done")]);
    let mut h = Harness::new(provider, journal);
    h.tools = vec![FakeTool {
        name: "fake_destructive",
        destructive: true,
    }];
    allow_alloc(&mut h.sandbox); // execute has no expectation
    let (engine, journal, provider, _) = h.engine();

    let report = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap();

    assert_eq!(report.status, TaskStatus::Completed);
    assert_eq!(report.tool_uses, 0);
    let result = &provider.request(0).messages[2].tool_results[0];
    assert!(result.is_error);
    assert!(
        result.content.contains("not run again"),
        "{}",
        result.content
    );
    let last_tool = journal.of_type(StepType::ToolCall).pop().unwrap();
    assert_eq!(
        last_tool.step.output.as_ref().unwrap()["outcome"],
        "not_rerun"
    );
}

#[tokio::test]
async fn resume_asks_a_person_before_rerunning_a_destructive_tool() {
    let journal = MemJournal::with(vec![
        old_start(),
        old_llm("calling", Some(("c1", "fake_destructive"))),
        old_tool("c1", "fake_destructive", StepStatus::Started, None),
        old_lost(),
    ]);
    let provider = FakeProvider::scripted(vec![text_reply("done")]);
    let store = Arc::new(MemApprovals::default());
    let approvals = Approvals::with_poll_interval(store.clone(), Duration::from_millis(1));
    let mut h = Harness::new(provider, journal);
    h.tools = vec![FakeTool {
        name: "fake_destructive",
        destructive: true,
    }];
    h.approvals = Some(approvals.clone());
    allow_alloc(&mut h.sandbox);
    h.sandbox
        .expect_execute()
        .times(1)
        .returning(|_, _, _| Ok(exec_ok("again")));
    let (engine, journal, ..) = h.engine();
    let (tx, mut rx) = mpsc::channel::<Event>(64);
    tokio::spawn(async move {
        while let Some(event) = rx.recv().await {
            if event.event_type == EventType::ToolPendingApproval {
                approvals
                    .resolve(&event.approval_id, true, "bob")
                    .await
                    .unwrap();
            }
        }
    });
    let opts = TaskOptions {
        event_sink: Some(tx),
        ..TaskOptions::default()
    };
    let report = engine.run_claimed(task(), &opts).await.unwrap();
    assert_eq!(report.tool_uses, 1);
    assert_eq!(journal.of_type(StepType::HumanDecision).len(), 1);
}

#[tokio::test]
async fn resume_after_finished_tools_runs_nothing_again() {
    let journal = MemJournal::with(vec![
        old_start(),
        old_llm("calling", Some(("c1", "bash"))),
        old_tool("c1", "bash", StepStatus::Started, None),
        old_tool("c1", "bash", StepStatus::Finished, Some("first try")),
        old_lost(),
    ]);
    let provider = FakeProvider::scripted(vec![text_reply("done")]);
    let mut h = Harness::new(provider, journal);
    allow_alloc(&mut h.sandbox); // execute has no expectation
    let (engine, _, provider, _) = h.engine();
    let report = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap();
    assert_eq!(report.output, "done");
    assert_eq!(
        provider.request(0).messages[2].tool_results[0].content,
        "first try"
    );
}

#[tokio::test]
async fn resume_after_the_final_response_only_finishes_the_task() {
    let journal = MemJournal::with(vec![old_start(), old_llm("all done", None), old_lost()]);
    let provider = FakeProvider::scripted(vec![]);
    let h = Harness::new(provider, journal);
    // Neither the provider nor the sandbox may be touched.
    let (engine, _, provider, finished) = h.engine();
    let report = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap();
    assert_eq!(report.status, TaskStatus::Completed);
    assert_eq!(report.output, "all done");
    assert_eq!(provider.calls(), 0);
    assert_eq!(finished.lock().unwrap()[0].result, "all done");
}

#[tokio::test]
async fn iterations_restart_with_each_resume() {
    let journal = MemJournal::with(vec![
        old_start(),
        old_llm("a", Some(("c1", "bash"))),
        old_tool("c1", "bash", StepStatus::Finished, Some("ok")),
        old_llm("b", Some(("c2", "bash"))),
        old_tool("c2", "bash", StepStatus::Finished, Some("ok")),
        row(
            StepType::Control,
            StepStatus::Finished,
            json!({}),
            Some(json!({"event": "interruption", "cause": "orchestrator", "reason": "limit"})),
        ),
    ]);
    let provider = FakeProvider::scripted(vec![text_reply("done")]);
    let mut h = Harness::new(provider, journal);
    h.settings.max_iterations = 2;
    allow_alloc(&mut h.sandbox);
    let (engine, ..) = h.engine();
    let report = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap();
    assert_eq!(report.status, TaskStatus::Completed);
}

#[tokio::test]
async fn lost_claim_stops_the_run_without_writing() {
    let provider = Arc::new(FakeProvider {
        hang: true,
        ..FakeProvider::default()
    });
    let mut h = Harness::new(provider, Arc::default());
    h.heartbeat_ok = false;
    allow_alloc(&mut h.sandbox);
    let (engine, journal, ..) = h.engine();
    // The mock queue has no `finish` call to make: a finish would be recorded
    // in `finished`; the assertion below checks it stayed empty.
    let err = tokio::time::timeout(
        Duration::from_secs(5),
        engine.run_claimed(task(), &TaskOptions::default()),
    )
    .await
    .expect("the heartbeat must stop the hung call")
    .unwrap_err();
    assert!(
        matches!(err, Error::ClaimLost { ref task_id } if task_id == "t-1"),
        "{err}"
    );
    assert_eq!(
        journal.shape(),
        ["control/finished"],
        "nothing after the loss"
    );
}

#[tokio::test]
async fn a_fenced_journal_write_means_the_claim_is_lost() {
    let journal = Arc::new(MemJournal::default());
    *journal.not_claimed.lock().unwrap() = true;
    let provider = FakeProvider::scripted(vec![]);
    let h = Harness::new(provider, journal);
    let (engine, ..) = h.engine();
    let err = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap_err();
    assert!(matches!(err, Error::ClaimLost { .. }), "{err}");
}

#[tokio::test]
async fn a_journal_that_cannot_be_written_stops_the_run_before_any_tool() {
    let journal = Arc::new(MemJournal::default());
    // The control step and the LLM step succeed; the permission step does not.
    *journal.fail_after.lock().unwrap() = Some(2);
    let provider = FakeProvider::scripted(vec![tool_call_reply("c", "c1", "bash")]);
    let mut h = Harness::new(provider, journal);
    allow_alloc(&mut h.sandbox); // execute has no expectation: no untraced step
    let (engine, journal, ..) = h.engine();
    let err = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            Error::Store {
                context: "append step",
                ..
            }
        ),
        "{err}"
    );
    assert_eq!(
        journal.shape(),
        ["control/finished", "llm_response/finished"]
    );
}

#[tokio::test]
async fn a_full_event_sink_never_blocks_the_run() {
    let provider = FakeProvider::scripted(vec![
        tool_call_reply("one", "c1", "bash"),
        text_reply("done"),
    ]);
    let mut h = Harness::new(provider, Arc::default());
    allow_alloc(&mut h.sandbox);
    h.sandbox
        .expect_execute()
        .returning(|_, _, _| Ok(exec_ok("ok")));
    let (engine, ..) = h.engine();
    let (tx, mut rx) = mpsc::channel(1);
    let opts = TaskOptions {
        event_sink: Some(tx),
        ..TaskOptions::default()
    };
    let report = tokio::time::timeout(Duration::from_secs(5), engine.run_claimed(task(), &opts))
        .await
        .expect("a full sink must not block")
        .unwrap();
    assert_eq!(report.status, TaskStatus::Completed);
    assert_eq!(rx.recv().await.unwrap().event_type, EventType::Text);
    drop(opts);
    assert!(rx.recv().await.is_none(), "the other events were dropped");
}

#[tokio::test]
async fn run_next_claims_and_runs() {
    let provider = FakeProvider::scripted(vec![text_reply("done")]);
    let journal: Arc<MemJournal> = Arc::default();
    let registry = Arc::new(Registry::new());
    registry.register_provider(provider);
    let mut queue = MockTaskQueue::new();
    queue
        .expect_claim_next()
        .times(1)
        .withf(|worker| worker == "w-1")
        .returning(|_| Ok(Some(task())));
    queue.expect_heartbeat().returning(|_, _| Ok(true));
    queue.expect_finish().returning(|_, _, _| Ok(true));
    let mut sandbox = MockSandbox::new();
    sandbox
        .expect_default_timeout()
        .return_const(Duration::from_secs(1));
    allow_alloc(&mut sandbox);
    let engine = Engine::new(Config {
        worker_id: "w-1".into(),
        queue: Arc::new(queue),
        journal,
        registry,
        sandbox: Arc::new(sandbox),
        permissions: Arc::new(Checker::new(
            fb_config::Auth::default(),
            Arc::new(NullAudit),
        )),
        task_tokens: None,
        api_base_url: String::new(),
        approvals: None,
        settings: Settings::default(),
    });
    let report: RunReport = engine
        .run_next(&TaskOptions::default())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(report.task_id, "t-1");
    assert_eq!(report.status, TaskStatus::Completed);
}

fn bare_engine(queue: MockTaskQueue) -> Engine {
    Engine::new(Config {
        worker_id: "w-2".into(),
        queue: Arc::new(queue),
        journal: Arc::new(MemJournal::default()),
        registry: Arc::new(Registry::new()),
        sandbox: Arc::new(MockSandbox::new()),
        permissions: Arc::new(Checker::new(
            fb_config::Auth::default(),
            Arc::new(NullAudit),
        )),
        task_tokens: None,
        api_base_url: String::new(),
        approvals: None,
        settings: Settings::default(),
    })
}

#[tokio::test]
async fn nothing_claimable_is_none() {
    let mut queue = MockTaskQueue::new();
    queue.expect_claim_next().returning(|_| Ok(None));
    queue
        .expect_claim()
        .withf(|task, worker| task == "gone" && worker == "w-2")
        .returning(|_, _| Ok(None));
    let engine = bare_engine(queue);
    assert!(
        engine
            .run_next(&TaskOptions::default())
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        engine
            .run_task("gone", &TaskOptions::default())
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn interrupt_lost_records_the_worker_lost_cause() {
    let mut queue = MockTaskQueue::new();
    queue
        .expect_interrupt_lost()
        .times(1)
        .withf(|stale, detector, control| {
            *stale == Duration::from_secs(60)
                && detector == "w-2"
                && control["event"] == "interruption"
                && control["cause"] == CAUSE_WORKER_LOST
        })
        .returning(|_, _, _| Ok(vec!["t-9".to_owned()]));
    let engine = bare_engine(queue);
    assert_eq!(engine.interrupt_lost().await.unwrap(), ["t-9"]);
}

#[tokio::test]
async fn a_finish_that_lost_the_claim_is_reported() {
    let provider = FakeProvider::scripted(vec![text_reply("done")]);
    let registry = Arc::new(Registry::new());
    registry.register_provider(provider);
    let mut queue = MockTaskQueue::new();
    queue.expect_heartbeat().returning(|_, _| Ok(true));
    queue.expect_finish().returning(|_, _, _| Ok(false));
    let mut sandbox = MockSandbox::new();
    sandbox
        .expect_default_timeout()
        .return_const(Duration::from_secs(1));
    allow_alloc(&mut sandbox);
    let engine = Engine::new(Config {
        worker_id: "w-1".into(),
        queue: Arc::new(queue),
        journal: Arc::new(MemJournal::default()),
        registry,
        sandbox: Arc::new(sandbox),
        permissions: Arc::new(Checker::new(
            fb_config::Auth::default(),
            Arc::new(NullAudit),
        )),
        task_tokens: None,
        api_base_url: String::new(),
        approvals: None,
        settings: Settings::default(),
    });
    let err = engine
        .run_claimed(task(), &TaskOptions::default())
        .await
        .unwrap_err();
    assert!(matches!(err, Error::ClaimLost { .. }), "{err}");
}
