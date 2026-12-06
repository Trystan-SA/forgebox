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

const MANAGEMENT_TOOL_NAMES: &[&str] = &[
    "list_agents",
    "get_agent",
    "create_agent",
    "update_agent",
    "delete_agent",
    "list_providers",
    "list_models_for_provider",
];

const MAX_TOKENS: i64 = 4096;

const SYSTEM_PROMPT: &str =
    "You are ForgeBox, an AI assistant that helps users accomplish tasks by using tools.
You run inside an isolated environment. Use the available tools to complete the user's request.
Be direct and efficient. Execute the task, don't just describe what you would do.";

const DECLINED: &str = "User declined to approve this action.";

const NOT_RERUN: &str = "This action was interrupted before its result was recorded and may \
    already have happened. It was not run again because it is destructive and no person could \
    be asked.";

fn friendly_provider_error(err: &fb_sdk::Error) -> String {
    let sentence = match err.kind() {
        Some(ErrorKind::RateLimit) => {
            "Rate limit exceeded. The provider is throttling requests \u{2014} wait a moment and try again, or switch to a different model."
        }
        Some(ErrorKind::Auth) => {
            "Provider authentication failed. The configured credentials are missing, expired, or unauthorized \u{2014} reconfigure the provider in Settings."
        }
        Some(ErrorKind::InputTooLarge) => {
            "The prompt is too large for this model's context window. Shorten it or pick a model with a larger context."
        }
        Some(ErrorKind::Transient) => {
            "The provider is temporarily unavailable. Try again in a moment."
        }
        Some(ErrorKind::CliBackend) | None => return format!("provider call: {err}"),
    };
    format!("{sentence} Provider error: {err}")
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub heartbeat_interval: Duration,
    pub stale_after: Duration,
    pub approval_timeout: Duration,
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

pub struct Config {
    pub worker_id: String,
    pub queue: Arc<dyn TaskQueue>,
    pub journal: Arc<dyn JournalStore>,
    pub registry: Arc<Registry>,
    pub sandbox: Arc<dyn Sandbox>,
    pub permissions: Arc<Checker>,
    pub task_tokens: Option<Arc<dyn TaskTokens>>,
    pub api_base_url: String,
    pub approvals: Option<Approvals>,
    pub settings: Settings,
}

#[derive(Debug, Clone, Default)]
pub struct TaskOptions {
    pub memory_mb: i64,
    pub vcpus: i64,
    pub timeout: Option<Duration>,
    pub network_access: bool,
    pub event_sink: Option<mpsc::Sender<Event>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunReport {
    pub task_id: String,
    pub status: TaskStatus,
    pub output: String,
    pub error: String,
    pub tool_uses: usize,
    pub cost: Cost,
    pub duration: Duration,
}

pub struct Engine {
    cfg: Config,
}

impl Engine {
    #[must_use]
    pub fn new(cfg: Config) -> Self {
        Self { cfg }
    }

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

enum Outcome {
    Completed(String),
    Failed(String),
    Interrupted(String),
}

struct Heartbeat {
    task: JoinHandle<()>,
    lost: mpsc::Receiver<()>,
}

impl Heartbeat {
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
            ticker.tick().await;
            loop {
                ticker.tick().await;
                match queue.heartbeat(&task_id, &worker_id).await {
                    Ok(true) => {}
                    Ok(false) => {
                        tracing::warn!(task_id, worker = %worker_id, "claim lost");
                        if tx.send(()).await.is_err() {
                            tracing::debug!(task_id, worker = %worker_id, "claim lost after the run had already ended");
                        }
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

    async fn lost(&mut self) {
        if self.lost.recv().await.is_none() {
            std::future::pending::<()>().await;
        }
    }
}

impl Drop for Heartbeat {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Run<'a> {
    engine: &'a Engine,
    task: TaskRecord,
    opts: &'a TaskOptions,
    state: RunState,
    heartbeat: Heartbeat,
    vm_id: Option<String>,
    token: Option<String>,
}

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
        self.record(step).await?;

        if !content.is_empty() {
            let mut event = Event::new(EventType::Text);
            event.text = content;
            self.emit(event);
        }
        Ok(None)
    }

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

    async fn guarded<F: std::future::Future>(&mut self, future: F) -> Result<F::Output> {
        tokio::select! {
            biased;
            () = self.heartbeat.lost() => Err(Error::ClaimLost { task_id: self.task.id.clone() }),
            value = future => Ok(value),
        }
    }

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

    #[rstest::rstest]
    #[case(Error::RateLimit("429 retry after 30s".into()), "429 retry after 30s")]
    #[case(Error::Auth("401 invalid x-api-key".into()), "401 invalid x-api-key")]
    #[case(
        Error::InputTooLarge("prompt is 250000 tokens, limit 200000".into()),
        "prompt is 250000 tokens, limit 200000"
    )]
    #[case(Error::Transient("503 overloaded".into()), "503 overloaded")]
    #[case(Error::CliBackend("claude exited with 2".into()), "claude exited with 2")]
    #[case(Error::other("connection reset by peer"), "connection reset by peer")]
    fn every_friendly_sentence_keeps_the_cause_of_the_provider(
        #[case] err: Error,
        #[case] cause: &str,
    ) {
        let got = friendly_provider_error(&err);
        assert!(got.contains(cause), "{err}: {got}");
    }
}
