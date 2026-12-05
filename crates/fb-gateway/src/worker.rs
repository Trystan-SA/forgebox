//! The in-process worker of the default single-binary deployment (specs
//! 14.3.2): the role that actually runs tasks next to the gateway.
//!
//! The Go gateway ran each task in a goroutine of the process that received
//! the request. Here the gateway only records the task (specs 14.3.3); this
//! worker claims and runs it through the engine, which journals every step
//! (specs 15.0.0). Two things feed it:
//!
//! - [`Worker`] as a [`TaskDispatcher`]: `POST /api/v1/tasks` hands over the
//!   task it just recorded, so it starts at once, with the per-task VM
//!   overrides of the request and a sink that forwards approval prompts to
//!   the requester's WebSocket (specs 5.4.1);
//! - [`Worker::run`]: polling loops that claim whatever is claimable (tasks
//!   recorded by other replicas, tasks interrupted by a lost worker, specs
//!   15.4.5) and a maintenance loop that interrupts tasks whose worker
//!   stopped heartbeating (specs 14.3.3).
//!
//! # Ownership
//!
//! Every run is one tokio task that owns its event sink and its semaphore
//! permit; a second task per run owns the receiving end of the sink and
//! publishes. [`Worker::run`] owns the polling and maintenance tasks and
//! stops them when its token is cancelled. A run is bounded by the shared
//! semaphore (`concurrency`), the per-worker limit specs 14.4.0 asks for.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use fb_engine::{Engine, EventType, RunReport, TaskOptions};
use fb_events::Event;
use fb_sdk::TaskStatus;
use serde_json::json;
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::ports::{DispatchRequest, EventPublisher, TaskDispatcher};

/// Events buffered between a run and its forwarder (Go: 32).
const SINK_BUFFER: usize = 32;

/// What the worker needs from the engine; [`Engine`] implements it.
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait TaskRunner: Send + Sync {
    /// Claims `task_id` and runs it; `None` when it is not claimable.
    async fn run_task(
        &self,
        task_id: &str,
        options: &TaskOptions,
    ) -> fb_engine::Result<Option<RunReport>>;

    /// Claims the oldest claimable task and runs it.
    async fn run_next(&self, options: &TaskOptions) -> fb_engine::Result<Option<RunReport>>;

    /// Interrupts running tasks whose worker stopped heartbeating.
    async fn interrupt_lost(&self) -> fb_engine::Result<Vec<String>>;
}

#[async_trait]
impl TaskRunner for Engine {
    async fn run_task(
        &self,
        task_id: &str,
        options: &TaskOptions,
    ) -> fb_engine::Result<Option<RunReport>> {
        Engine::run_task(self, task_id, options).await
    }

    async fn run_next(&self, options: &TaskOptions) -> fb_engine::Result<Option<RunReport>> {
        Engine::run_next(self, options).await
    }

    async fn interrupt_lost(&self) -> fb_engine::Result<Vec<String>> {
        Engine::interrupt_lost(self).await
    }
}

/// Tunables of the worker.
#[derive(Debug, Clone)]
pub struct WorkerConfig {
    /// Most runs at once in this process.
    pub concurrency: usize,
    /// Pause of a polling loop that found nothing to claim.
    pub poll_interval: Duration,
    /// Period of the lost-worker sweep.
    pub maintenance_interval: Duration,
    /// Options of the tasks claimed by polling (no per-task overrides are
    /// stored with a task, specs 7.4.4.1).
    pub base_options: TaskOptions,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            concurrency: 4,
            poll_interval: Duration::from_secs(2),
            maintenance_interval: Duration::from_secs(15),
            base_options: TaskOptions::default(),
        }
    }
}

struct Inner {
    runner: Arc<dyn TaskRunner>,
    events: Arc<dyn EventPublisher>,
    slots: Arc<Semaphore>,
    config: WorkerConfig,
}

/// Runs tasks in this process. Cheap to clone.
#[derive(Clone)]
pub struct Worker {
    inner: Arc<Inner>,
}

impl Worker {
    /// A worker over `runner`, publishing approval events to `events`.
    pub fn new(
        runner: Arc<dyn TaskRunner>,
        events: Arc<dyn EventPublisher>,
        config: WorkerConfig,
    ) -> Self {
        let permits = config.concurrency.max(1);
        Self {
            inner: Arc::new(Inner {
                runner,
                events,
                slots: Arc::new(Semaphore::new(permits)),
                config,
            }),
        }
    }

    /// Polls for claimable tasks and sweeps for lost workers until
    /// `shutdown` is cancelled. Runs already started finish or are
    /// abandoned with their claim (another worker resumes them after the
    /// heartbeat goes stale).
    pub async fn run(&self, shutdown: CancellationToken) {
        let mut tasks = JoinSet::new();
        for _ in 0..self.inner.config.concurrency.max(1) {
            let inner = Arc::clone(&self.inner);
            tasks.spawn(poll_loop(inner, shutdown.clone()));
        }
        let inner = Arc::clone(&self.inner);
        tasks.spawn(maintenance_loop(inner, shutdown.clone()));
        shutdown.cancelled().await;
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
    }
}

#[async_trait]
impl TaskDispatcher for Worker {
    async fn dispatch(&self, request: DispatchRequest) {
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move { inner.run_dispatched(request).await });
    }
}

impl Inner {
    async fn run_dispatched(&self, request: DispatchRequest) {
        let Ok(_permit) = Arc::clone(&self.slots).acquire_owned().await else {
            return;
        };
        let (sink, events) = mpsc::channel(SINK_BUFFER);
        let forwarder = tokio::spawn(forward_events(
            Arc::clone(&self.events),
            events,
            request.task_id.clone(),
            request.audience.clone(),
        ));
        let options = TaskOptions {
            memory_mb: request.options.memory_mb,
            vcpus: request.options.vcpus,
            timeout: request.options.timeout,
            network_access: request.options.network_access,
            event_sink: Some(sink),
        };
        let result = self.runner.run_task(&request.task_id, &options).await;
        // Closing the sink ends the forwarder once it has drained.
        drop(options);
        if let Err(err) = forwarder.await {
            tracing::error!(task_id = %request.task_id, error = %err, "event forwarder");
        }
        log_outcome(&request.task_id, result);
    }
}

fn log_outcome(task_id: &str, result: fb_engine::Result<Option<RunReport>>) {
    match result {
        Ok(Some(report)) => match report.status {
            TaskStatus::Completed => {
                tracing::info!(task_id, tool_uses = report.tool_uses, "task completed");
            }
            TaskStatus::Interrupted => {
                tracing::warn!(task_id, reason = %report.error, "task interrupted");
            }
            _ => tracing::error!(task_id, error = %report.error, "task failed"),
        },
        Ok(None) => tracing::debug!(task_id, "task not claimable here"),
        Err(err) => tracing::error!(task_id, error = %err, "task run failed"),
    }
}

/// Republishes the approval-related engine events on the bus for the
/// requester (specs 5.4.1). Text and tool events are not forwarded: text
/// reaches the dashboard through the provider's `task.token` path.
async fn forward_events(
    bus: Arc<dyn EventPublisher>,
    mut events: mpsc::Receiver<fb_engine::Event>,
    task_id: String,
    audience: String,
) {
    while let Some(event) = events.recv().await {
        let published = match event.event_type {
            EventType::ToolPendingApproval => Event::new("task.tool_pending_approval", &audience)
                .with_payload(json!({
                    "task_id": task_id,
                    "approval_id": event.approval_id,
                    "tool_call": event.tool_call,
                })),
            EventType::ToolApprovalResolved => Event::new("task.tool_approval_resolved", &audience)
                .with_payload(json!({
                    "task_id": task_id,
                    "approval_id": event.approval_id,
                    "approved": event.approved,
                })),
            _ => continue,
        };
        if audience.is_empty() {
            continue;
        }
        if let Err(err) = bus.publish(&published).await {
            tracing::warn!(task_id = %task_id, error = %err, "publish approval event");
        }
    }
}

async fn poll_loop(inner: Arc<Inner>, shutdown: CancellationToken) {
    loop {
        let Ok(permit) = Arc::clone(&inner.slots).acquire_owned().await else {
            return;
        };
        let claimed = inner.runner.run_next(&inner.config.base_options).await;
        drop(permit);
        let idle = match claimed {
            Ok(Some(report)) => {
                log_outcome(&report.task_id.clone(), Ok(Some(report)));
                false
            }
            Ok(None) => true,
            Err(err) => {
                tracing::error!(error = %err, "claim next task");
                true
            }
        };
        if idle {
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = tokio::time::sleep(inner.config.poll_interval) => {}
            }
        } else if shutdown.is_cancelled() {
            return;
        }
    }
}

async fn maintenance_loop(inner: Arc<Inner>, shutdown: CancellationToken) {
    loop {
        match inner.runner.interrupt_lost().await {
            Ok(lost) if !lost.is_empty() => {
                tracing::warn!(count = lost.len(), "interrupted tasks of lost workers");
            }
            Ok(_) => {}
            Err(err) => tracing::error!(error = %err, "interrupt lost tasks"),
        }
        tokio::select! {
            () = shutdown.cancelled() => return,
            () = tokio::time::sleep(inner.config.maintenance_interval) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use fb_sdk::ToolCall;
    use mockall::predicate::always;
    use serde_json::Value;

    use super::*;
    use crate::ports::{MockEventPublisher, RunOptions};

    fn request(audience: &str) -> DispatchRequest {
        DispatchRequest {
            task_id: "t1".into(),
            user_id: "u".into(),
            audience: audience.into(),
            options: RunOptions {
                memory_mb: 512,
                vcpus: 2,
                timeout: Some(Duration::from_secs(5)),
                network_access: true,
            },
        }
    }

    fn report(status: TaskStatus) -> RunReport {
        RunReport {
            task_id: "t1".into(),
            status,
            output: String::new(),
            error: String::new(),
            tool_uses: 0,
            cost: fb_engine::Cost::default(),
            duration: Duration::ZERO,
        }
    }

    fn engine_event(event_type: EventType) -> fb_engine::Event {
        fb_engine::Event {
            event_type,
            text: String::new(),
            tool_call: Some(ToolCall {
                id: "c1".into(),
                name: "bash".into(),
                input: json!({}),
            }),
            result: None,
            error: String::new(),
            approval_id: "a1".into(),
            approved: true,
        }
    }

    #[tokio::test]
    async fn dispatch_passes_overrides_and_forwards_approval_events() {
        let mut runner = MockTaskRunner::new();
        runner
            .expect_run_task()
            .withf(|id, opts| {
                id == "t1"
                    && opts.memory_mb == 512
                    && opts.vcpus == 2
                    && opts.timeout == Some(Duration::from_secs(5))
                    && opts.network_access
                    && opts.event_sink.is_some()
            })
            .returning(|_, opts| {
                let sink = opts.event_sink.clone().expect("sink");
                sink.try_send(engine_event(EventType::ToolPendingApproval))
                    .unwrap();
                sink.try_send(engine_event(EventType::Text)).unwrap();
                sink.try_send(engine_event(EventType::ToolApprovalResolved))
                    .unwrap();
                Ok(Some(report(TaskStatus::Completed)))
            });
        let (seen_tx, mut seen_rx) = mpsc::unbounded_channel::<Event>();
        let mut bus = MockEventPublisher::new();
        bus.expect_publish().with(always()).returning(move |event| {
            seen_tx.send(event.clone()).unwrap();
            Ok(())
        });

        let worker = Worker::new(Arc::new(runner), Arc::new(bus), WorkerConfig::default());
        worker.dispatch(request("tok:abc")).await;

        let first = tokio::time::timeout(Duration::from_secs(2), seen_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first.event_type, "task.tool_pending_approval");
        assert_eq!(first.user_id, "tok:abc");
        assert_eq!(
            first.payload.unwrap(),
            json!({"task_id": "t1", "approval_id": "a1",
                   "tool_call": {"id": "c1", "name": "bash", "input": {}}})
        );
        let second = tokio::time::timeout(Duration::from_secs(2), seen_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(second.event_type, "task.tool_approval_resolved");
        assert_eq!(
            second.payload.unwrap(),
            json!({"task_id": "t1", "approval_id": "a1", "approved": true})
        );
        // The plain text event is not forwarded.
        assert!(
            tokio::time::timeout(Duration::from_millis(100), seen_rx.recv())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn events_without_audience_are_not_published() {
        let bus: Arc<dyn EventPublisher> = Arc::new(MockEventPublisher::new());
        let (tx, rx) = mpsc::channel(4);
        tx.send(engine_event(EventType::ToolPendingApproval))
            .await
            .unwrap();
        drop(tx);
        // A publish call would panic: the mock has no expectation.
        forward_events(bus, rx, "t1".into(), String::new()).await;
    }

    #[tokio::test]
    async fn polling_claims_until_idle_and_sweeps() {
        let mut runner = MockTaskRunner::new();
        let mut calls = 0;
        runner.expect_run_next().returning(move |_| {
            calls += 1;
            if calls == 1 {
                Ok(Some(report(TaskStatus::Failed)))
            } else {
                Ok(None)
            }
        });
        let (swept_tx, mut swept_rx) = mpsc::unbounded_channel::<()>();
        runner.expect_interrupt_lost().returning(move || {
            swept_tx.send(()).unwrap();
            Ok(vec!["lost-task".to_owned()])
        });

        let worker = Worker::new(
            Arc::new(runner),
            Arc::new(MockEventPublisher::new()),
            WorkerConfig {
                concurrency: 1,
                poll_interval: Duration::from_millis(10),
                maintenance_interval: Duration::from_millis(10),
                base_options: TaskOptions::default(),
            },
        );
        let shutdown = CancellationToken::new();
        let handle = tokio::spawn({
            let worker = worker.clone();
            let shutdown = shutdown.clone();
            async move { worker.run(shutdown).await }
        });
        tokio::time::timeout(Duration::from_secs(2), swept_rx.recv())
            .await
            .unwrap()
            .unwrap();
        shutdown.cancel();
        tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .unwrap()
            .unwrap();
    }

    #[test]
    fn payload_shape_of_missing_tool_call_is_null() {
        let mut event = engine_event(EventType::ToolPendingApproval);
        event.tool_call = None;
        let payload = json!({"tool_call": event.tool_call});
        assert_eq!(payload["tool_call"], Value::Null);
    }
}
