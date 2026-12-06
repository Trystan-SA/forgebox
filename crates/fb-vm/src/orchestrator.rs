use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tracing::{debug, info};
use uuid::Uuid;

use crate::local::LocalExecutor;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Active {
    config: AllocRequest,
    env_vars: HashMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllocRequest {
    pub memory_mb: i64,
    pub vcpus: i64,
    pub timeout: Duration,
    pub network_access: bool,
    pub control_plane_access: bool,
    pub env_vars: HashMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecResult {
    pub content: String,
    pub is_error: bool,
    pub duration_ms: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("VM {vm_id} not found")]
    VmNotFound { vm_id: String },
    #[error("unsupported vm.mode {mode:?}: only \"local\" exists")]
    UnsupportedMode { mode: String },
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Default)]
struct State {
    active: HashMap<String, Active>,
}

struct Inner {
    cfg: fb_config::Vm,
    local: LocalExecutor,
    state: Mutex<State>,
}

#[derive(Clone)]
pub struct Orchestrator {
    inner: Arc<Inner>,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn short_uuid(len: usize) -> String {
    Uuid::new_v4().to_string().chars().take(len).collect()
}

impl Orchestrator {
    pub fn new(cfg: &fb_config::Vm) -> Result<Self> {
        if !cfg.mode.is_empty() && cfg.mode != "local" {
            return Err(Error::UnsupportedMode {
                mode: cfg.mode.clone(),
            });
        }
        info!("VM orchestrator starting in LOCAL mode (no isolation)");
        Ok(Self {
            inner: Arc::new(Inner {
                cfg: cfg.clone(),
                local: LocalExecutor::new(),
                state: Mutex::new(State::default()),
            }),
        })
    }

    pub async fn allocate(&self, req: &AllocRequest) -> Result<String> {
        let mut req = req.clone();
        if req.timeout.is_zero() {
            req.timeout = self.inner.cfg.default_timeout;
        }
        let id = format!("local-{}", short_uuid(8));
        self.inner.lock().active.insert(
            id.clone(),
            Active {
                env_vars: req.env_vars.clone(),
                config: req,
            },
        );
        Ok(id)
    }

    pub async fn execute(&self, vm_id: &str, tool_name: &str, input: &[u8]) -> Result<ExecResult> {
        let active = self.inner.lock().active.get(vm_id).cloned();
        let Some(active) = active else {
            return Err(Error::VmNotFound {
                vm_id: vm_id.to_string(),
            });
        };
        Ok(self
            .inner
            .local
            .execute(tool_name, input, &active.env_vars, active.config.timeout)
            .await)
    }

    pub async fn release(&self, vm_id: &str) {
        if self.inner.lock().active.remove(vm_id).is_some() {
            debug!(vm_id, "released local executor");
        }
    }

    pub async fn shutdown(&self) {
        self.inner.lock().active.clear();
        info!("local orchestrator shut down");
    }

    pub fn active(&self) -> usize {
        self.inner.lock().active.len()
    }

    pub fn default_timeout(&self) -> Duration {
        self.inner.cfg.default_timeout
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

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
            assert_eq!(o.active(), 0);
        }
    }

    #[rstest::rstest]
    #[case("firecracker")]
    #[case("container")]
    #[case("anything-else")]
    fn a_mode_other_than_local_is_refused(#[case] mode: &str) {
        let err = Orchestrator::new(&fb_config::Vm {
            mode: mode.into(),
            ..fb_config::Vm::default()
        })
        .err()
        .unwrap();
        assert!(matches!(err, Error::UnsupportedMode { .. }));
        assert_eq!(
            err.to_string(),
            format!("unsupported vm.mode {mode:?}: only \"local\" exists")
        );
    }

    #[tokio::test]
    async fn local_round_trip() {
        let o = local();
        let id = o.allocate(&AllocRequest::default()).await.unwrap();
        assert!(id.starts_with("local-"));
        assert_eq!(id.len(), "local-".len() + 8);
        assert_eq!(o.active(), 1);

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
        assert_eq!(o.active(), 0);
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
            local: LocalExecutor::with_registry(registry),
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
    async fn local_shutdown_clears_active() {
        let o = local();
        o.allocate(&AllocRequest::default()).await.unwrap();
        o.shutdown().await;
        assert_eq!(o.active(), 0);
    }
}
