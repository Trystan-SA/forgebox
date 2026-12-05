//! The orchestrator: VM pool, active table and execution routing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use tracing::{debug, info, warn};
use uuid::Uuid;

use crate::local::LocalExecutor;

/// VM status constants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Booted, waiting in the pool.
    Ready,
    /// Allocated to a task.
    Running,
    /// Being destroyed.
    Stopping,
}

/// A running Firecracker microVM (or a virtual one in local mode).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vm {
    /// Identifier handed to the caller.
    pub id: String,
    /// Lifecycle state.
    pub status: Status,
    /// The request this VM currently serves.
    pub config: AllocRequest,
    /// Boot time.
    pub booted_at: SystemTime,
    /// vsock address of the in-VM agent (empty in local mode).
    pub agent_addr: String,
    /// Per-allocation env vars (e.g. `FORGEBOX_API_TOKEN`).
    pub env_vars: HashMap<String, String>,
}

/// Configures a new VM allocation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllocRequest {
    /// Guest memory in MB; 0 means the configured default (firecracker mode).
    pub memory_mb: i64,
    /// Guest vCPUs; 0 means the configured default (firecracker mode).
    pub vcpus: i64,
    /// Per-call tool deadline; zero means the configured default timeout.
    pub timeout: Duration,
    /// Whether the guest gets network access.
    pub network_access: bool,
    /// Grants narrow egress to `FORGEBOX_API_URL` only.
    pub control_plane_access: bool,
    /// Injected as guest env (e.g. `FORGEBOX_API_TOKEN`).
    pub env_vars: HashMap<String, String>,
}

/// Output of a tool execution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecResult {
    /// Text returned to the LLM.
    pub content: String,
    /// Whether the content describes a failure.
    pub is_error: bool,
    /// Wall-clock duration of the tool call.
    pub duration_ms: i64,
}

/// VM boot failure. No variant exists yet: booting is a stub that cannot fail.
#[derive(Debug, thiserror::Error)]
pub enum BootError {}

/// Failure of the call to the in-VM agent.
#[derive(Debug, thiserror::Error)]
pub enum AgentCallError {
    /// The vsock transport is a stub.
    #[error("firecracker agent communication not yet implemented")]
    NotImplemented,
}

/// Orchestrator errors.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// `execute` was given an unknown (or already released) VM id.
    #[error("VM {vm_id} not found")]
    VmNotFound {
        /// The requested id.
        vm_id: String,
    },
    /// On-demand boot failed.
    #[error("boot VM: {0}")]
    Boot(#[source] BootError),
    /// The in-VM agent call failed.
    #[error("agent call: {0}")]
    AgentCall(#[source] AgentCallError),
}

/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Local,
    Firecracker,
}

#[derive(Default)]
struct State {
    pool: Vec<Vm>,
    active: HashMap<String, Vm>,
}

struct Inner {
    cfg: fb_config::Vm,
    mode: Mode,
    local: Option<LocalExecutor>,
    // std Mutex, held only for map operations and never across an `.await`.
    state: Mutex<State>,
}

/// Manages tool execution environments.
///
/// Cheap to clone; clones share the pool and active table (owned by this process only).
#[derive(Clone)]
pub struct Orchestrator {
    inner: Arc<Inner>,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn boot_vm(&self, req: &AllocRequest) -> std::result::Result<Vm, BootError> {
        let id = short_uuid(12);
        debug!(vm_id = %id, memory_mb = req.memory_mb, vcpus = req.vcpus, "booting VM");
        debug!(vm_id = %id, enabled = req.control_plane_access, "VM control plane access");

        let vm = Vm {
            agent_addr: format!("vsock://{id}:{}", 10000),
            id,
            status: Status::Ready,
            config: req.clone(),
            booted_at: SystemTime::now(),
            env_vars: req.env_vars.clone(),
        };

        // TODO: Firecracker SDK calls:
        // machine, _ := firecracker.NewMachine(ctx, firecrackerCfg)
        // machine.Start(ctx)
        // waitForAgent(ctx, vm)

        Ok(vm)
    }

    fn destroy_vm(&self, vm: &Vm) {
        debug!(vm_id = %vm.id, "destroying VM");
        // TODO: machine.Shutdown(ctx) + cleanup overlay + release network
    }

    async fn call_agent(
        &self,
        _vm: &Vm,
        _tool_name: &str,
        _input: &[u8],
    ) -> std::result::Result<ExecResult, AgentCallError> {
        // TODO: gRPC-over-vsock call to fb-agent
        Err(AgentCallError::NotImplemented)
    }

    fn default_boot_request(&self) -> AllocRequest {
        AllocRequest {
            memory_mb: self.cfg.default_memory_mb,
            vcpus: self.cfg.default_vcpus,
            ..AllocRequest::default()
        }
    }

    fn replenish_pool(&self) {
        let needed = self.cfg.pool_size - self.lock().pool.len() as i64;
        for _ in 0..needed {
            match self.boot_vm(&self.default_boot_request()) {
                Ok(vm) => self.lock().pool.push(vm),
                Err(err) => {
                    warn!(error = %err, "failed to replenish pool");
                    return;
                }
            }
        }
    }
}

fn short_uuid(len: usize) -> String {
    Uuid::new_v4().to_string().chars().take(len).collect()
}

impl Orchestrator {
    /// Creates an orchestrator. An empty mode or `"local"` is local mode; any other
    /// value is firecracker mode (as in Go). Firecracker mode pre-boots `pool_size` VMs.
    pub fn new(cfg: &fb_config::Vm) -> Result<Self> {
        let mode = if cfg.mode.is_empty() || cfg.mode == "local" {
            Mode::Local
        } else {
            Mode::Firecracker
        };
        let inner = Inner {
            cfg: cfg.clone(),
            mode,
            local: (mode == Mode::Local).then(LocalExecutor::new),
            state: Mutex::new(State::default()),
        };

        if mode == Mode::Local {
            info!("VM orchestrator starting in LOCAL mode (no isolation)");
            return Ok(Self {
                inner: Arc::new(inner),
            });
        }

        info!(
            pool_size = cfg.pool_size,
            "VM orchestrator starting in FIRECRACKER mode"
        );
        for index in 0..cfg.pool_size {
            match inner.boot_vm(&inner.default_boot_request()) {
                Ok(vm) => inner.lock().pool.push(vm),
                Err(err) => {
                    warn!(index, error = %err, "failed to pre-boot VM");
                }
            }
        }
        info!(available = inner.lock().pool.len(), "VM pool ready");
        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    /// Assigns a VM from the pool or boots a fresh one. In local mode returns a
    /// virtual VM id immediately. Firecracker mode spawns a pool refill task, so it
    /// must run inside a Tokio runtime.
    pub async fn allocate(&self, req: &AllocRequest) -> Result<String> {
        let mut req = req.clone();
        if req.timeout.is_zero() {
            req.timeout = self.inner.cfg.default_timeout;
        }

        if self.inner.mode == Mode::Local {
            let id = format!("local-{}", short_uuid(8));
            self.inner.lock().active.insert(
                id.clone(),
                Vm {
                    id: id.clone(),
                    status: Status::Running,
                    env_vars: req.env_vars.clone(),
                    config: req,
                    booted_at: SystemTime::now(),
                    agent_addr: String::new(),
                },
            );
            return Ok(id);
        }

        let mut state = self.inner.lock();
        if req.memory_mb == 0 {
            req.memory_mb = self.inner.cfg.default_memory_mb;
        }
        if req.vcpus == 0 {
            req.vcpus = self.inner.cfg.default_vcpus;
        }

        if let Some(mut vm) = state.pool.pop() {
            vm.status = Status::Running;
            vm.env_vars = req.env_vars.clone();
            vm.config = req;
            let id = vm.id.clone();
            state.active.insert(id.clone(), vm);
            drop(state);
            let inner = Arc::clone(&self.inner);
            tokio::spawn(async move { inner.replenish_pool() });
            debug!(vm_id = %id, "allocated VM from pool");
            return Ok(id);
        }

        warn!("VM pool exhausted, booting on-demand");
        let mut vm = self.inner.boot_vm(&req).map_err(Error::Boot)?;
        vm.status = Status::Running;
        let id = vm.id.clone();
        state.active.insert(id.clone(), vm);
        Ok(id)
    }

    /// Runs a tool inside the given VM (or in-process in local mode).
    ///
    /// Local mode: unknown tools and tool failures are `Ok` results with `is_error`.
    /// Firecracker mode: always `Err(Error::AgentCall(..))` until the vsock call exists.
    pub async fn execute(&self, vm_id: &str, tool_name: &str, input: &[u8]) -> Result<ExecResult> {
        let vm = self.inner.lock().active.get(vm_id).cloned();
        let Some(vm) = vm else {
            return Err(Error::VmNotFound {
                vm_id: vm_id.to_string(),
            });
        };

        if let Some(local) = &self.inner.local {
            return Ok(local
                .execute(tool_name, input, &vm.env_vars, vm.config.timeout)
                .await);
        }

        if !vm.env_vars.is_empty() {
            debug!(vm_id = %vm.id, env_count = vm.env_vars.len(), "VM env injection deferred (firecracker mode)");
        }
        let start = Instant::now();
        // The Go per-call deadline only bounds the stubbed agent call, which returns at once.
        let mut result = self
            .inner
            .call_agent(&vm, tool_name, input)
            .await
            .map_err(Error::AgentCall)?;
        result.duration_ms = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
        Ok(result)
    }

    /// Destroys a VM and returns its resources. Unknown ids are ignored.
    pub async fn release(&self, vm_id: &str) {
        let vm = self.inner.lock().active.remove(vm_id);
        let Some(mut vm) = vm else {
            return;
        };

        if self.inner.mode == Mode::Local {
            debug!(vm_id, "released local executor");
            return;
        }

        vm.status = Status::Stopping;
        self.inner.destroy_vm(&vm);
        debug!(vm_id, "released VM");
    }

    /// Stops all active VMs and drains the pool.
    pub async fn shutdown(&self) {
        let mut state = self.inner.lock();
        if self.inner.mode == Mode::Local {
            state.active.clear();
            info!("local orchestrator shut down");
            return;
        }

        for vm in state.active.values() {
            self.inner.destroy_vm(vm);
        }
        for vm in &state.pool {
            self.inner.destroy_vm(vm);
        }
        state.active.clear();
        state.pool.clear();
        info!("VM orchestrator shut down");
    }

    /// Returns `(pool size, active VM count)`.
    pub fn status(&self) -> (usize, usize) {
        let state = self.inner.lock();
        (state.pool.len(), state.active.len())
    }

    /// The configured default per-task timeout.
    pub fn default_timeout(&self) -> Duration {
        self.inner.cfg.default_timeout
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use fb_agent::tools::agent_crud::ListAgentsTool;
    use fb_agent::tools::{CancellationToken, Registry, Tool, ToolError, ToolResult};
    use serde_json::json;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::local::env_from_context;

    fn local() -> Orchestrator {
        Orchestrator::new(&fb_config::Vm::default()).unwrap()
    }

    fn fc(pool_size: i64) -> Orchestrator {
        Orchestrator::new(&fb_config::Vm {
            mode: "firecracker".into(),
            pool_size,
            default_memory_mb: 512,
            default_vcpus: 2,
            ..fb_config::Vm::default()
        })
        .unwrap()
    }

    fn bytes(v: serde_json::Value) -> Vec<u8> {
        serde_json::to_vec(&v).unwrap()
    }

    #[test]
    fn default_mode_is_local() {
        assert_eq!(fb_config::Vm::default().mode, "local");
        for mode in ["", "local"] {
            let o = Orchestrator::new(&fb_config::Vm {
                mode: mode.into(),
                ..fb_config::Vm::default()
            })
            .unwrap();
            assert!(o.inner.mode == Mode::Local);
            assert!(o.inner.local.is_some());
        }
        let o = Orchestrator::new(&fb_config::Vm {
            mode: "anything-else".into(),
            pool_size: 0,
            ..fb_config::Vm::default()
        })
        .unwrap();
        assert!(o.inner.mode == Mode::Firecracker);
    }

    #[tokio::test]
    async fn local_round_trip() {
        let o = local();
        let id = o.allocate(&AllocRequest::default()).await.unwrap();
        assert!(id.starts_with("local-"));
        assert_eq!(id.len(), "local-".len() + 8);
        assert_eq!(o.status(), (0, 1));

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sub/a.txt");
        let file = file.to_str().unwrap();

        let w = o
            .execute(
                &id,
                "file_write",
                &bytes(json!({"path": file, "content": "hello\n"})),
            )
            .await
            .unwrap();
        assert!(!w.is_error, "{}", w.content);
        let r = o
            .execute(&id, "file_read", &bytes(json!({"path": file})))
            .await
            .unwrap();
        assert!(!r.is_error);
        assert!(r.content.contains("hello"), "{}", r.content);
        let b = o
            .execute(&id, "bash", &bytes(json!({"command": "echo hi"})))
            .await
            .unwrap();
        assert!(!b.is_error);
        assert!(b.content.contains("hi"), "{}", b.content);

        o.release(&id).await;
        assert_eq!(o.status(), (0, 0));
        let err = o.execute(&id, "bash", b"{}").await.unwrap_err();
        assert_eq!(err.to_string(), format!("VM {id} not found"));
        o.release(&id).await;
    }

    #[tokio::test]
    async fn unknown_vm_and_tool() {
        let o = local();
        let err = o.execute("nope", "bash", b"{}").await.unwrap_err();
        assert!(matches!(err, Error::VmNotFound { .. }));
        assert_eq!(err.to_string(), "VM nope not found");

        let id = o.allocate(&AllocRequest::default()).await.unwrap();
        for tool in [
            "nonexistent",
            "list_agents",
            "create_agent",
            "list_providers",
        ] {
            let r = o.execute(&id, tool, b"{}").await.unwrap();
            assert_eq!(
                r,
                ExecResult {
                    content: format!("unknown tool: {tool}"),
                    is_error: true,
                    duration_ms: 0
                }
            );
        }
    }

    #[tokio::test]
    async fn invalid_input_is_tool_error_result() {
        let o = local();
        let id = o.allocate(&AllocRequest::default()).await.unwrap();
        let r = o.execute(&id, "bash", b"not json").await.unwrap();
        assert!(r.is_error);
        assert!(r.content.starts_with("tool error: "), "{}", r.content);
    }

    #[tokio::test]
    async fn timeout_cancels_tool() {
        let o = local();
        let id = o
            .allocate(&AllocRequest {
                timeout: Duration::from_millis(200),
                ..AllocRequest::default()
            })
            .await
            .unwrap();
        let start = Instant::now();
        let r = o
            .execute(&id, "bash", &bytes(json!({"command": "sleep 20"})))
            .await
            .unwrap();
        assert!(start.elapsed() < Duration::from_secs(10));
        assert!(r.is_error, "{}", r.content);
        assert!(r.content.starts_with("exit code "), "{}", r.content);
        assert!(r.duration_ms < 10_000);
    }

    #[tokio::test]
    async fn zero_timeout_uses_config_default_and_zero_default_expires_at_once() {
        let o = Orchestrator::new(&fb_config::Vm {
            default_timeout: Duration::from_secs(7),
            ..fb_config::Vm::default()
        })
        .unwrap();
        let id = o.allocate(&AllocRequest::default()).await.unwrap();
        assert_eq!(
            o.inner.lock().active[&id].config.timeout,
            Duration::from_secs(7)
        );
        assert_eq!(o.default_timeout(), Duration::from_secs(7));

        let o = Orchestrator::new(&fb_config::Vm {
            default_timeout: Duration::ZERO,
            ..fb_config::Vm::default()
        })
        .unwrap();
        let id = o.allocate(&AllocRequest::default()).await.unwrap();
        let r = o
            .execute(&id, "bash", &bytes(json!({"command": "sleep 20"})))
            .await
            .unwrap();
        assert!(r.duration_ms < 10_000);
    }

    struct EnvEcho;

    #[async_trait]
    impl Tool for EnvEcho {
        fn name(&self) -> &str {
            "env_echo"
        }

        async fn execute(
            &self,
            _ctx: &CancellationToken,
            _input: &[u8],
        ) -> std::result::Result<ToolResult, ToolError> {
            let env = env_from_context();
            Ok(ToolResult::ok(match env {
                Some(env) => format!("{}|{}", env["FORGEBOX_API_URL"], env["FORGEBOX_API_TOKEN"]),
                None => "none".into(),
            }))
        }
    }

    struct ListViaEnv;

    #[async_trait]
    impl Tool for ListViaEnv {
        fn name(&self) -> &str {
            "list_agents"
        }

        async fn execute(
            &self,
            ctx: &CancellationToken,
            input: &[u8],
        ) -> std::result::Result<ToolResult, ToolError> {
            let env = env_from_context().unwrap_or_default();
            let tool = ListAgentsTool {
                config: Some(fb_agent::tools::agent_crud::ApiConfig {
                    url: env.get("FORGEBOX_API_URL").cloned().unwrap_or_default(),
                    token: env.get("FORGEBOX_API_TOKEN").cloned().unwrap_or_default(),
                }),
            };
            tool.execute(ctx, input).await
        }
    }

    fn orch_with(tools: Vec<Arc<dyn Tool>>) -> Orchestrator {
        let o = local();
        let mut registry = Registry::new();
        for t in tools {
            registry.register(t);
        }
        let inner = Arc::new(Inner {
            cfg: fb_config::Vm::default(),
            mode: Mode::Local,
            local: Some(LocalExecutor::with_registry(registry)),
            state: Mutex::new(State::default()),
        });
        drop(o);
        Orchestrator { inner }
    }

    fn env(url: &str, token: &str) -> HashMap<String, String> {
        HashMap::from([
            ("FORGEBOX_API_URL".to_string(), url.to_string()),
            ("FORGEBOX_API_TOKEN".to_string(), token.to_string()),
        ])
    }

    #[tokio::test]
    async fn env_reaches_tool_via_context_only() {
        let o = orch_with(vec![Arc::new(EnvEcho)]);
        let with = o
            .allocate(&AllocRequest {
                env_vars: env("http://x", "tok"),
                ..AllocRequest::default()
            })
            .await
            .unwrap();
        let without = o.allocate(&AllocRequest::default()).await.unwrap();
        assert_eq!(
            o.execute(&with, "env_echo", b"{}").await.unwrap().content,
            "http://x|tok"
        );
        assert_eq!(
            o.execute(&without, "env_echo", b"{}")
                .await
                .unwrap()
                .content,
            "none"
        );
        assert!(env_from_context().is_none());
    }

    #[tokio::test]
    async fn env_reaches_management_tool_with_injected_config() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/agents"))
            .and(header("authorization", "Bearer tok"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"agents":[]}"#))
            .mount(&server)
            .await;
        let o = orch_with(vec![Arc::new(ListViaEnv)]);
        let id = o
            .allocate(&AllocRequest {
                env_vars: env(&server.uri(), "tok"),
                ..AllocRequest::default()
            })
            .await
            .unwrap();
        let r = o.execute(&id, "list_agents", b"{}").await.unwrap();
        assert!(!r.is_error, "{}", r.content);
        assert!(r.content.contains("agents"), "{}", r.content);
    }

    #[tokio::test]
    async fn firecracker_pool_preboot_and_allocate() {
        let o = fc(2);
        assert_eq!(o.status(), (2, 0));
        {
            let st = o.inner.lock();
            for vm in &st.pool {
                assert_eq!(vm.status, Status::Ready);
                assert_eq!(vm.id.len(), 12);
                assert_eq!(vm.agent_addr, format!("vsock://{}:10000", vm.id));
                assert_eq!(vm.config.memory_mb, 512);
                assert_eq!(vm.config.vcpus, 2);
            }
        }
        let id = o
            .allocate(&AllocRequest {
                env_vars: env("u", "t"),
                ..AllocRequest::default()
            })
            .await
            .unwrap();
        assert_eq!(id.len(), 12);
        {
            let st = o.inner.lock();
            let vm = &st.active[&id];
            assert_eq!(vm.status, Status::Running);
            assert_eq!(vm.env_vars["FORGEBOX_API_TOKEN"], "t");
            assert_eq!(vm.config.memory_mb, 512);
        }
        for _ in 0..100 {
            if o.status() == (2, 1) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(o.status(), (2, 1));
    }

    #[tokio::test]
    async fn firecracker_on_demand_when_pool_empty_and_no_limit() {
        let o = fc(0);
        assert_eq!(o.status(), (0, 0));
        let mut ids = Vec::new();
        for _ in 0..5 {
            ids.push(o.allocate(&AllocRequest::default()).await.unwrap());
        }
        assert_eq!(o.status(), (0, 5));
        let st = o.inner.lock();
        assert_eq!(st.active[&ids[0]].status, Status::Running);
        assert_eq!(st.active[&ids[0]].config.vcpus, 2);
    }

    #[tokio::test]
    async fn firecracker_execute_is_stub_error() {
        let o = fc(0);
        let id = o
            .allocate(&AllocRequest {
                env_vars: env("u", "t"),
                ..AllocRequest::default()
            })
            .await
            .unwrap();
        let err = o.execute(&id, "bash", b"{}").await.unwrap_err();
        assert!(matches!(
            err,
            Error::AgentCall(AgentCallError::NotImplemented)
        ));
        assert_eq!(
            err.to_string(),
            "agent call: firecracker agent communication not yet implemented"
        );
        let err = o.execute("missing", "bash", b"{}").await.unwrap_err();
        assert_eq!(err.to_string(), "VM missing not found");
    }

    #[tokio::test]
    async fn firecracker_release_and_shutdown() {
        let o = fc(1);
        let id = o.allocate(&AllocRequest::default()).await.unwrap();
        o.release(&id).await;
        o.release(&id).await;
        o.release("unknown").await;
        for _ in 0..100 {
            if o.status() == (1, 0) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(o.status(), (1, 0));
        let _ = o.allocate(&AllocRequest::default()).await.unwrap();
        o.shutdown().await;
        assert_eq!(o.status(), (0, 0));
    }

    #[tokio::test]
    async fn local_shutdown_clears_active() {
        let o = local();
        o.allocate(&AllocRequest::default()).await.unwrap();
        o.shutdown().await;
        assert_eq!(o.status(), (0, 0));
    }
}
