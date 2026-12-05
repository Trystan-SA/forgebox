//! The task-execution engine: claims a task, runs the LLM tool-call loop and
//! writes every step to the journal as it happens (specs 7.2.5, 14.3.3,
//! 15.0.0).
//!
//! # What differs from the Go engine
//!
//! The Go `Run` held the conversation in a local slice and returned when the
//! task ended. Here nothing the run needs lives in the process: the task comes
//! from the PostgreSQL queue (claimed with a heartbeat), the conversation is
//! rebuilt from the journal ([`RunState::replay`]), and each LLM response,
//! tool call, permission decision and human decision is committed before the
//! run moves on (specs 15.2.2). A run that lost its worker is marked
//! interrupted by another worker ([`Engine::interrupt_lost`]) and continues
//! from its last committed step on whichever worker claims it next.
//!
//! # Ownership
//!
//! One run is one future, [`Engine::run_claimed`], owned by the caller. It
//! owns its [`RunState`] and spawns exactly one task, the heartbeat, which
//! owns a queue handle and a sender; the run owns the receiver and a
//! [`Heartbeat`] guard that aborts the task when the run ends, however it
//! ends. Claim loss travels over that channel (tokio mpsc, no shared state):
//! the run drops whatever it was waiting for and returns
//! [`Error::ClaimLost`], writing nothing more.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use fb_permissions::Checker;
use fb_plugins::Registry;
use fb_sdk::{
    CompletionRequest, CompletionResponse, ErrorKind, ProviderPlugin, TaskRecord, TaskStatus,
    ToolCall, ToolDef, ToolPlugin, ToolResult,
};
use fb_storage::{
    CAUSE_WORKER_LOST, Finish, JournalStore, NewStep, StepStatus, StepType, TaskQueue,
};
use fb_vm::AllocRequest;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::approvals::{self, Approvals, Decision};
use crate::error::{Error, Result};
use crate::events::{Cost, Event, EventType};
use crate::journal::{
    ControlEvent, ControlOutput, DecisionInput, DecisionOutput, LlmInput, LlmOutput,
    PermissionInput, PermissionOutput, RunState, ToolInput, ToolOutcome, ToolOutput, encode,
};
use crate::ports::{Sandbox, TaskTokens};

/// In-VM tools that need an authenticated callback to the gateway. The engine
/// consults this on every task to decide whether to grant control-plane access
/// and inject the API token. Keep in sync with `fb-plugins` and
/// `specs/5.0.0-management-tools.md` 5.1.0.
const MANAGEMENT_TOOL_NAMES: &[&str] = &[
    "list_agents",
    "get_agent",
    "create_agent",
    "update_agent",
    "delete_agent",
    "list_providers",
    "list_models_for_provider",
];

/// Output token cap of each LLM call, as in Go.
const MAX_TOKENS: i64 = 4096;

const SYSTEM_PROMPT: &str =
    "You are ForgeBox, an AI assistant that helps users accomplish tasks by using tools.
You run inside an isolated environment. Use the available tools to complete the user's request.
Be direct and efficient. Execute the task, don't just describe what you would do.";

/// Result text fed back to the LLM when a person declines (Go text).
const DECLINED: &str = "User declined to approve this action.";

/// Result text for a destructive call that may already have run and cannot be
/// asked about (specs 15.4.4).
const NOT_RERUN: &str = "This action was interrupted before its result was recorded and may \
    already have happened. It was not run again because it is destructive and no person could \
    be asked.";

/// User-facing text of a failed provider call, ported from the Go gateway's
/// `friendlyTaskError`: the four provider sentinels get a short sentence, any
/// other error keeps its full text (prefixed `provider call:`).
fn friendly_provider_error(err: &fb_sdk::Error) -> String {
    match err.kind() {
        Some(ErrorKind::RateLimit) => "Rate limit exceeded. The provider is throttling requests \u{2014} wait a moment and try again, or switch to a different model.".to_owned(),
        Some(ErrorKind::Auth) => "Provider authentication failed. The configured credentials are missing, expired, or unauthorized \u{2014} reconfigure the provider in Settings.".to_owned(),
        Some(ErrorKind::InputTooLarge) => "The prompt is too large for this model's context window. Shorten it or pick a model with a larger context.".to_owned(),
        Some(ErrorKind::Transient) => "The provider is temporarily unavailable. Try again in a moment.".to_owned(),
        Some(ErrorKind::CliBackend) | None => format!("provider call: {err}"),
    }
}

/// Tunables of the engine. The values are operational defaults, not specified
/// anywhere (14.3.3 requires a heartbeat but gives no period).
#[derive(Debug, Clone)]
pub struct Settings {
    /// How often a running task's heartbeat is recorded.
    pub heartbeat_interval: Duration,
    /// A running task whose last heartbeat is older than this is lost
    /// ([`Engine::interrupt_lost`]). Must exceed several heartbeat intervals.
    pub stale_after: Duration,
    /// How long a person has to answer a destructive-action prompt.
    pub approval_timeout: Duration,
    /// LLM responses allowed per start or resume of a run.
    pub max_iterations: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            heartbeat_interval: Duration::from_secs(10),
            stale_after: Duration::from_secs(60),
            approval_timeout: approvals::DEFAULT_TIMEOUT,
            max_iterations: 50,
        }
    }
}

/// The dependencies of the engine.
pub struct Config {
    /// Identity of this worker in claims and in the journal.
    pub worker_id: String,
    /// The task queue and claims.
    pub queue: Arc<dyn TaskQueue>,
    /// The step journal.
    pub journal: Arc<dyn JournalStore>,
    /// Providers and tools.
    pub registry: Arc<Registry>,
    /// Where tools run.
    pub sandbox: Arc<dyn Sandbox>,
    /// Permission checks.
    pub permissions: Arc<Checker>,
    /// Optional; `None` disables token issuance (one-shot CLI mode).
    pub task_tokens: Option<Arc<dyn TaskTokens>>,
    /// Gateway base URL injected as `FORGEBOX_API_URL`.
    pub api_base_url: String,
    /// Optional; `None` disables the destructive-action gate (one-shot CLI
    /// mode).
    pub approvals: Option<Approvals>,
    /// Tunables.
    pub settings: Settings,
}

/// Per-run overrides. The queue stores none of them (the tasks table has no
/// such columns), so [`Engine::run_next`] callers pass the same ones to every
/// task of a worker.
#[derive(Debug, Clone, Default)]
pub struct TaskOptions {
    /// Guest memory in MB; 0 means the sandbox default.
    pub memory_mb: i64,
    /// Guest vCPUs; 0 means the sandbox default.
    pub vcpus: i64,
    /// Per-task timeout; `None` adopts the sandbox default up-front so the VM
    /// and the API token lifetime agree (specs 5.3.0).
    pub timeout: Option<Duration>,
    /// Whether the guest gets network access.
    pub network_access: bool,
    /// Receives streaming events. Delivery never blocks: a full sink drops
    /// the event.
    pub event_sink: Option<mpsc::Sender<Event>>,
}

/// How a run ended on this worker.
#[derive(Debug, Clone, PartialEq)]
pub struct RunReport {
    /// The task.
    pub task_id: String,
    /// `Completed`, `Failed`, or `Interrupted` (cut by the engine; it does
    /// not resume by itself, specs 15.4.5).
    pub status: TaskStatus,
    /// Final text of the last LLM response, when completed.
    pub output: String,
    /// Why the run failed or was interrupted.
    pub error: String,
    /// Tool calls the sandbox ran, over the whole journal.
    pub tool_uses: usize,
    /// Tokens and cost over the whole journal, all workers included.
    pub cost: Cost,
    /// Time spent on this worker.
    pub duration: Duration,
}

/// Executes tasks.
pub struct Engine {
    cfg: Config,
}

impl Engine {
    /// Creates an engine.
    #[must_use]
    pub fn new(cfg: Config) -> Self {
        Self { cfg }
    }

    /// Claims the oldest claimable task, runs it to the end on this worker
    /// and reports. `None` when nothing is claimable. A claimable task is
    /// pending, or interrupted by a lost worker (specs 15.4.5).
    pub async fn run_next(&self, opts: &TaskOptions) -> Result<Option<RunReport>> {
        let claimed = self
            .cfg
            .queue
            .claim_next(&self.cfg.worker_id)
            .await
            .map_err(Error::store("claim next task"))?;
        match claimed {
            Some(task) => self.run_claimed(task, opts).await.map(Some),
            None => Ok(None),
        }
    }

    /// Like [`Engine::run_next`] for one task. `None` when it is not
    /// claimable (unknown, running elsewhere, finished, or interrupted on
    /// purpose).
    pub async fn run_task(&self, task_id: &str, opts: &TaskOptions) -> Result<Option<RunReport>> {
        let claimed = self
            .cfg
            .queue
            .claim(task_id, &self.cfg.worker_id)
            .await
            .map_err(Error::store("claim task"))?;
        match claimed {
            Some(task) => self.run_claimed(task, opts).await.map(Some),
            None => Ok(None),
        }
    }

    /// Marks running tasks whose worker stopped heartbeating as interrupted
    /// (specs 14.3.3, 15.3.2) and returns their ids. Every worker should call
    /// it periodically; running it on all replicas at once is safe (specs
    /// 14.2.6). The interrupted tasks are then claimable again.
    pub async fn interrupt_lost(&self) -> Result<Vec<String>> {
        let control = encode(
            "encode control output",
            &ControlOutput {
                event: ControlEvent::Interruption,
                cause: Some(CAUSE_WORKER_LOST.to_owned()),
                reason: format!(
                    "no heartbeat for {:?}, detected by worker {}",
                    self.cfg.settings.stale_after, self.cfg.worker_id
                ),
            },
        )?;
        let lost = self
            .cfg
            .queue
            .interrupt_lost(self.cfg.settings.stale_after, &self.cfg.worker_id, &control)
            .await
            .map_err(Error::store("interrupt lost tasks"))?;
        for task_id in &lost {
            tracing::warn!(task_id, worker = %self.cfg.worker_id, "task interrupted: worker lost");
        }
        Ok(lost)
    }

    /// Runs a task this worker has just claimed (`status` `Running`), from
    /// its first step or from its last committed one. Returns once the run is
    /// completed, failed or interrupted. A provider or sandbox failure is a
    /// failed report, not an error.
    ///
    /// # Errors
    ///
    /// [`Error::ClaimLost`] when another worker took the task over; the run
    /// stops without writing. Other errors mean the journal or the queue could
    /// not be used: the run stops (specs 15.2.4) and, its heartbeat gone,
    /// is picked up by [`Engine::interrupt_lost`].
    pub async fn run_claimed(&self, task: TaskRecord, opts: &TaskOptions) -> Result<RunReport> {
        let started = Instant::now();
        let steps = self
            .cfg
            .journal
            .list_steps(&task.id)
            .await
            .map_err(Error::store("read journal"))?;
        let resuming = !steps.is_empty();
        let state = RunState::replay(&task.id, &task.prompt, &steps)?;
        let heartbeat = Heartbeat::spawn(
            Arc::clone(&self.cfg.queue),
            task.id.clone(),
            self.cfg.worker_id.clone(),
            self.cfg.settings.heartbeat_interval,
        );
        let mut run = Run {
            engine: self,
            task,
            opts,
            state,
            heartbeat,
            vm_id: None,
            token: None,
        };
        let driven = run.drive(resuming).await;
        run.cleanup().await;
        let outcome = driven?;

        let (status, output, error) = match outcome {
            Outcome::Completed(output) => (TaskStatus::Completed, output, String::new()),
            Outcome::Failed(error) => (TaskStatus::Failed, String::new(), error),
            Outcome::Interrupted(reason) => (TaskStatus::Interrupted, String::new(), reason),
        };
        let finish = Finish {
            status,
            result: output.clone(),
            error: error.clone(),
        };
        let held = self
            .cfg
            .queue
            .finish(&run.task.id, &self.cfg.worker_id, &finish)
            .await
            .map_err(Error::store("finish task"))?;
        if !held {
            return Err(Error::ClaimLost {
                task_id: run.task.id,
            });
        }
        tracing::info!(
            task_id = %run.task.id,
            status = status.as_str(),
            tool_uses = run.state.tool_uses,
            "task run ended"
        );
        Ok(RunReport {
            task_id: run.task.id,
            status,
            output,
            error,
            tool_uses: run.state.tool_uses,
            cost: run.state.cost,
            duration: started.elapsed(),
        })
    }
}

/// How the loop ended.
enum Outcome {
    Completed(String),
    Failed(String),
    Interrupted(String),
}

/// Heartbeats of one claim. Dropping it stops the heartbeat task.
struct Heartbeat {
    task: JoinHandle<()>,
    lost: mpsc::Receiver<()>,
}

impl Heartbeat {
    /// Spawns the task that records a heartbeat every `interval` and sends on
    /// the channel, once, when the claim is no longer this worker's.
    fn spawn(
        queue: Arc<dyn TaskQueue>,
        task_id: String,
        worker_id: String,
        interval: Duration,
    ) -> Self {
        let (tx, lost) = mpsc::channel(1);
        let task = tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // The claim itself just set the first heartbeat.
            ticker.tick().await;
            loop {
                ticker.tick().await;
                match queue.heartbeat(&task_id, &worker_id).await {
                    Ok(true) => {}
                    Ok(false) => {
                        tracing::warn!(task_id, worker = %worker_id, "claim lost");
                        // The receiver may already be gone: the run ended.
                        let _ = tx.send(()).await;
                        return;
                    }
                    Err(err) => {
                        tracing::warn!(task_id, worker = %worker_id, error = %err, "heartbeat failed");
                    }
                }
            }
        });
        Self { task, lost }
    }

    /// Resolves when the claim was lost; never resolves otherwise.
    async fn lost(&mut self) {
        if self.lost.recv().await.is_none() {
            // The heartbeat task ended without reporting a loss.
            std::future::pending::<()>().await;
        }
    }
}

impl Drop for Heartbeat {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// One run on this worker.
struct Run<'a> {
    engine: &'a Engine,
    task: TaskRecord,
    opts: &'a TaskOptions,
    state: RunState,
    heartbeat: Heartbeat,
    vm_id: Option<String>,
    token: Option<String>,
}

/// What the loop needs from the registry, resolved once per run.
struct Toolbox {
    provider: Arc<dyn ProviderPlugin>,
    defs: Vec<ToolDef>,
    by_name: HashMap<String, Arc<dyn ToolPlugin>>,
}

impl Run<'_> {
    fn cfg(&self) -> &Config {
        &self.engine.cfg
    }

    async fn drive(&mut self, resuming: bool) -> Result<Outcome> {
        let (event, reason) = if resuming {
            (
                ControlEvent::Resume,
                format!("continued by worker {}", self.cfg().worker_id),
            )
        } else {
            (
                ControlEvent::Start,
                format!("started by worker {}", self.cfg().worker_id),
            )
        };
        self.record_control(
            event,
            None,
            reason,
            format!("worker:{}", self.cfg().worker_id),
        )
        .await?;

        if let Some(output) = self.state.final_output.clone() {
            // The last response was journaled but the task row was not
            // finished: nothing is left to run.
            return Ok(Outcome::Completed(output));
        }

        let toolbox = match self.toolbox() {
            Ok(toolbox) => toolbox,
            Err(message) => return Ok(Outcome::Failed(message)),
        };
        if let Err(message) = self.prepare_sandbox(&toolbox).await? {
            return Ok(Outcome::Failed(message));
        }
        self.run_loop(&toolbox).await
    }

    fn toolbox(&self) -> std::result::Result<Toolbox, String> {
        let provider = self
            .cfg()
            .registry
            .get_provider(&self.task.provider)
            .map_err(|e| format!("provider {:?}: {e}", self.task.provider))?;
        let tools = self.cfg().registry.list_tools();
        let defs = tools
            .iter()
            .map(|t| {
                let schema = t.schema();
                ToolDef {
                    name: schema.name,
                    description: schema.description,
                    input_schema: schema.input_schema,
                }
            })
            .collect();
        let by_name = tools
            .iter()
            .map(|t| (t.name().to_owned(), Arc::clone(t)))
            .collect();
        Ok(Toolbox {
            provider,
            defs,
            by_name,
        })
    }

    /// Issues the API token and boots the VM. The outer error is a journal or
    /// queue failure; the inner one a failure of the run.
    async fn prepare_sandbox(
        &mut self,
        toolbox: &Toolbox,
    ) -> Result<std::result::Result<(), String>> {
        let timeout = self
            .opts
            .timeout
            .filter(|t| !t.is_zero())
            .unwrap_or_else(|| self.cfg().sandbox.default_timeout());

        let mut api_token = String::new();
        if let Some(tokens) = self.cfg().task_tokens.clone() {
            match tokens
                .issue(&self.task.user_id, &self.task.id, timeout)
                .await
            {
                Ok(token) => {
                    api_token.clone_from(&token);
                    self.token = Some(token);
                }
                Err(err) => return Ok(Err(format!("issue task token: {err}"))),
            }
        }

        let control_plane = toolbox
            .defs
            .iter()
            .any(|d| MANAGEMENT_TOOL_NAMES.contains(&d.name.as_str()));
        let request = AllocRequest {
            memory_mb: self.opts.memory_mb,
            vcpus: self.opts.vcpus,
            timeout,
            network_access: self.opts.network_access,
            control_plane_access: control_plane,
            env_vars: HashMap::from([
                (
                    "FORGEBOX_API_URL".to_owned(),
                    self.cfg().api_base_url.clone(),
                ),
                ("FORGEBOX_API_TOKEN".to_owned(), api_token),
            ]),
        };
        match self.cfg().sandbox.allocate(&request).await {
            Ok(id) => {
                self.vm_id = Some(id);
                Ok(Ok(()))
            }
            Err(err) => Ok(Err(format!("allocate VM: {err}"))),
        }
    }

    /// Releases the VM and revokes the token, whatever the outcome (the Go
    /// `defer`s).
    async fn cleanup(&mut self) {
        if let Some(vm_id) = self.vm_id.take() {
            self.cfg().sandbox.release(&vm_id).await;
        }
        if let (Some(token), Some(tokens)) = (self.token.take(), self.cfg().task_tokens.clone())
            && let Err(err) = tokens.revoke(&token).await
        {
            tracing::warn!(task_id = %self.task.id, error = %err, "revoke task token failed");
        }
    }

    async fn run_loop(&mut self, toolbox: &Toolbox) -> Result<Outcome> {
        loop {
            if let Some(output) = self.state.final_output.clone() {
                return Ok(Outcome::Completed(output));
            }
            if self.state.open.is_some() {
                self.run_open_calls(toolbox).await?;
                continue;
            }
            if self.state.iterations >= self.cfg().settings.max_iterations {
                let reason = format!(
                    "iteration limit of {} LLM responses reached",
                    self.cfg().settings.max_iterations
                );
                self.record_control(
                    ControlEvent::Interruption,
                    Some("orchestrator".to_owned()),
                    reason.clone(),
                    "engine".to_owned(),
                )
                .await?;
                return Ok(Outcome::Interrupted(reason));
            }
            if let Some(failure) = self.llm_turn(toolbox).await? {
                return Ok(Outcome::Failed(failure));
            }
        }
    }

    /// One LLM call and its step. `Some(message)` when the provider failed.
    async fn llm_turn(&mut self, toolbox: &Toolbox) -> Result<Option<String>> {
        let request = CompletionRequest {
            model: self.task.model.clone(),
            messages: self.state.messages.clone(),
            tools: toolbox.defs.clone(),
            max_tokens: MAX_TOKENS,
            system_prompt: SYSTEM_PROMPT.to_owned(),
            ..CompletionRequest::default()
        };
        let started_at = Utc::now();
        let response = self.guarded(toolbox.provider.complete(&request)).await?;
        let response = match response {
            Ok(response) => response,
            Err(err) => return Ok(Some(friendly_provider_error(&err))),
        };
        let CompletionResponse {
            content,
            tool_calls,
            stop_reason,
            usage,
        } = response;

        let input = encode(
            "encode llm input",
            &LlmInput {
                model: request.model,
                max_tokens: MAX_TOKENS,
                tools: toolbox.defs.iter().map(|d| d.name.clone()).collect(),
                history_through: self.state.last_position,
            },
        )?;
        let output = encode(
            "encode llm output",
            &LlmOutput {
                content: content.clone(),
                tool_calls,
                stop_reason,
            },
        )?;
        let mut step = self.new_step(
            StepType::LlmResponse,
            StepStatus::Finished,
            format!("user:{}", self.task.user_id),
            started_at,
            input,
        );
        step.ended_at = Some(Utc::now());
        step.output = Some(output);
        step.tokens_in = usage.input_tokens;
        step.tokens_out = usage.output_tokens;
        // The response is in the journal before any tool it asks for runs
        // (specs 15.2.2).
        self.record(step).await?;

        if !content.is_empty() {
            let mut event = Event::new(EventType::Text);
            event.text = content;
            self.emit(event);
        }
        Ok(None)
    }

    /// Runs the calls of the open turn that have no result yet.
    async fn run_open_calls(&mut self, toolbox: &Toolbox) -> Result<()> {
        let pending: Vec<(ToolCall, bool)> = self
            .state
            .open
            .as_ref()
            .map(|turn| {
                turn.calls
                    .iter()
                    .filter(|c| c.result.is_none())
                    .map(|c| (c.call.clone(), c.in_doubt))
                    .collect()
            })
            .unwrap_or_default();
        for (call, in_doubt) in pending {
            self.run_call(toolbox, call, in_doubt).await?;
        }
        Ok(())
    }

    async fn run_call(&mut self, toolbox: &Toolbox, call: ToolCall, in_doubt: bool) -> Result<()> {
        let mut event = Event::new(EventType::ToolCall);
        event.tool_call = Some(call.clone());
        self.emit(event);

        // A call in doubt was allowed before the interruption: the journal
        // has its permission decision.
        if !in_doubt {
            let started_at = Utc::now();
            let decision = self
                .cfg()
                .permissions
                .check(&self.task.user_id, &call.name, &call.input)
                .await;
            let input = encode(
                "encode permission input",
                &PermissionInput {
                    tool_call_id: call.id.clone(),
                    tool: call.name.clone(),
                    user_id: self.task.user_id.clone(),
                },
            )?;
            let output = encode(
                "encode permission output",
                &PermissionOutput {
                    allowed: decision.is_allowed(),
                    reason: decision.reason().to_owned(),
                },
            )?;
            let mut step = self.new_step(
                StepType::PermissionDecision,
                StepStatus::Finished,
                "llm".to_owned(),
                started_at,
                input,
            );
            step.ended_at = Some(Utc::now());
            step.output = Some(output);
            self.record(step).await?;

            if !decision.is_allowed() {
                tracing::warn!(
                    tool = %call.name,
                    user = %self.task.user_id,
                    reason = decision.reason(),
                    "tool call denied"
                );
                let content = format!("Permission denied: {}", decision.reason());
                return self
                    .finish_call(&call, ToolOutcome::PermissionDenied, content, true, None)
                    .await;
            }
        }

        // Destructive-action confirmation gate (specs 5.4.0). Timeout, drop
        // and denial all become a synthesized "declined" result.
        let destructive = toolbox
            .by_name
            .get(&call.name)
            .is_some_and(|t| t.is_destructive(&call.input));
        if destructive {
            match self.cfg().approvals.clone() {
                Some(approvals) => {
                    if !self.ask_person(&approvals, &call).await? {
                        return self
                            .finish_call(
                                &call,
                                ToolOutcome::Declined,
                                DECLINED.to_owned(),
                                true,
                                None,
                            )
                            .await;
                    }
                }
                None if in_doubt => {
                    return self
                        .finish_call(
                            &call,
                            ToolOutcome::NotRerun,
                            NOT_RERUN.to_owned(),
                            true,
                            None,
                        )
                        .await;
                }
                None => {}
            }
        }

        self.execute_call(&call).await
    }

    /// Puts the destructive call to a person and journals the decision.
    async fn ask_person(&mut self, approvals: &Approvals, call: &ToolCall) -> Result<bool> {
        let started_at = Utc::now();
        let approval_id = approvals
            .register(&self.task.id, &call.id, &call.name)
            .await?;
        let mut pending = Event::new(EventType::ToolPendingApproval);
        pending.tool_call = Some(call.clone());
        pending.approval_id.clone_from(&approval_id);
        self.emit(pending);

        let timeout = self.cfg().settings.approval_timeout;
        let decision = self
            .guarded(approvals.await_decision(&approval_id, timeout))
            .await??;

        let mut resolved = Event::new(EventType::ToolApprovalResolved);
        resolved.approval_id.clone_from(&approval_id);
        resolved.approved = decision.is_approved();
        self.emit(resolved);

        let input = encode(
            "encode decision input",
            &DecisionInput {
                approval_id,
                tool_call_id: call.id.clone(),
                tool: call.name.clone(),
                input: call.input.clone(),
            },
        )?;
        let output = encode(
            "encode decision output",
            &DecisionOutput {
                approved: decision.is_approved(),
                decided_by: decision.decided_by().map(str::to_owned),
                timed_out: decision == Decision::TimedOut,
            },
        )?;
        let mut step = self.new_step(
            StepType::HumanDecision,
            StepStatus::Finished,
            "llm".to_owned(),
            started_at,
            input,
        );
        step.ended_at = Some(Utc::now());
        step.output = Some(output);
        self.record(step).await?;
        Ok(decision.is_approved())
    }

    /// Writes the call as started, runs it in the VM, writes it as finished
    /// (specs 15.2.3).
    async fn execute_call(&mut self, call: &ToolCall) -> Result<()> {
        let started_at = Utc::now();
        let input = encode(
            "encode tool input",
            &ToolInput {
                tool_call_id: call.id.clone(),
                name: call.name.clone(),
                input: call.input.clone(),
            },
        )?;
        let started = self.new_step(
            StepType::ToolCall,
            StepStatus::Started,
            "llm".to_owned(),
            started_at,
            input,
        );
        let started_position = self.record(started).await?;

        let Some(vm_id) = self.vm_id.clone() else {
            return Err(Error::journal(
                &self.task.id,
                "tool call before the VM was allocated",
            ));
        };
        let payload =
            serde_json::to_vec(&call.input).map_err(Error::payload("encode tool input"))?;
        let sandbox = Arc::clone(&self.cfg().sandbox);
        let executed = self
            .guarded(sandbox.execute(&vm_id, &call.name, &payload))
            .await?;
        let (outcome, content, is_error, duration_ms) = match executed {
            Ok(result) => (
                ToolOutcome::Executed,
                result.content,
                result.is_error,
                Some(result.duration_ms),
            ),
            Err(err) => (
                ToolOutcome::ExecutionError,
                format!("Execution error: {err}"),
                true,
                None,
            ),
        };
        self.finish_call_as(
            call,
            outcome,
            content.clone(),
            is_error,
            duration_ms,
            Some(started_position),
            started_at,
        )
        .await?;
        if outcome == ToolOutcome::Executed {
            let mut event = Event::new(EventType::ToolResult);
            event.result = Some(ToolResult {
                tool_call_id: call.id.clone(),
                content,
                is_error,
            });
            self.emit(event);
        }
        Ok(())
    }

    /// Journals a call that never reached the VM (denied, declined, not
    /// re-run) with its result, in one finished row.
    async fn finish_call(
        &mut self,
        call: &ToolCall,
        outcome: ToolOutcome,
        content: String,
        is_error: bool,
        duration_ms: Option<i64>,
    ) -> Result<()> {
        self.finish_call_as(
            call,
            outcome,
            content,
            is_error,
            duration_ms,
            None,
            Utc::now(),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn finish_call_as(
        &mut self,
        call: &ToolCall,
        outcome: ToolOutcome,
        content: String,
        is_error: bool,
        duration_ms: Option<i64>,
        started_position: Option<i64>,
        started_at: DateTime<Utc>,
    ) -> Result<()> {
        let input = encode(
            "encode tool input",
            &ToolInput {
                tool_call_id: call.id.clone(),
                name: call.name.clone(),
                input: call.input.clone(),
            },
        )?;
        let output = encode(
            "encode tool output",
            &ToolOutput {
                content,
                is_error,
                outcome,
                duration_ms,
            },
        )?;
        let mut step = self.new_step(
            StepType::ToolCall,
            StepStatus::Finished,
            "llm".to_owned(),
            started_at,
            input,
        );
        step.started_position = started_position;
        step.ended_at = Some(Utc::now());
        step.output = Some(output);
        // The result is in the journal before it goes back to the LLM
        // (specs 15.2.2).
        self.record(step).await?;
        Ok(())
    }

    async fn record_control(
        &mut self,
        event: ControlEvent,
        cause: Option<String>,
        reason: String,
        triggered_by: String,
    ) -> Result<()> {
        let output = encode(
            "encode control output",
            &ControlOutput {
                event,
                cause,
                reason,
            },
        )?;
        let now = Utc::now();
        let mut step = self.new_step(
            StepType::Control,
            StepStatus::Finished,
            triggered_by,
            now,
            Value::Object(serde_json::Map::new()),
        );
        step.ended_at = Some(now);
        step.output = Some(output);
        self.record(step).await?;
        Ok(())
    }

    fn new_step(
        &self,
        step_type: StepType,
        status: StepStatus,
        triggered_by: String,
        started_at: DateTime<Utc>,
        input: Value,
    ) -> NewStep {
        NewStep {
            task_id: self.task.id.clone(),
            step_type,
            status,
            parent_position: None,
            started_position: None,
            triggered_by,
            worker_id: self.cfg().worker_id.clone(),
            started_at,
            ended_at: None,
            input,
            output: None,
            tokens_in: 0,
            tokens_out: 0,
            cost: 0.0,
        }
    }

    /// Commits a step, then applies it to the state. If the step cannot be
    /// written, the run stops (specs 15.2.4).
    async fn record(&mut self, step: NewStep) -> Result<i64> {
        let position = self
            .cfg()
            .journal
            .append_step(&step)
            .await
            .map_err(Error::store("append step"))?;
        self.state.apply(position, &step)?;
        Ok(position)
    }

    /// Awaits `future` unless the claim is lost first, in which case the
    /// future is dropped (cancelling it) and the run stops.
    async fn guarded<F: std::future::Future>(&mut self, future: F) -> Result<F::Output> {
        tokio::select! {
            biased;
            () = self.heartbeat.lost() => Err(Error::ClaimLost { task_id: self.task.id.clone() }),
            value = future => Ok(value),
        }
    }

    /// Sends an event to the sink without ever blocking the run.
    fn emit(&self, event: Event) {
        let Some(sink) = &self.opts.event_sink else {
            return;
        };
        match sink.try_send(event) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(event)) => {
                tracing::warn!(event_type = ?event.event_type, "event sink full, dropping event");
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                tracing::debug!("event sink closed");
            }
        }
    }
}

#[cfg(test)]
mod friendly_error_tests {
    use super::friendly_provider_error;
    use fb_sdk::Error;

    #[test]
    fn sentinels_get_the_go_sentences_and_others_keep_their_text() {
        let cases = [
            (Error::RateLimit("x".into()), "Rate limit exceeded."),
            (Error::Auth("x".into()), "Provider authentication failed."),
            (Error::InputTooLarge("x".into()), "The prompt is too large"),
            (
                Error::Transient("x".into()),
                "The provider is temporarily unavailable.",
            ),
            (
                Error::CliBackend("x".into()),
                "provider call: x: provider cli backend error",
            ),
            (Error::other("boom"), "provider call: boom"),
        ];
        for (err, want) in cases {
            let got = friendly_provider_error(&err);
            assert!(got.starts_with(want), "{err}: {got}");
        }
    }
}
