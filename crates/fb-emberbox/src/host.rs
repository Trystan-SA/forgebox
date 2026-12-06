use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use fb_agent::tools::{CancellationToken, Registry};
use serde_json::Value;
use uuid::Uuid;

use crate::{AllocRequest, Backend, Error, ExecResult, Handle};

tokio::task_local! {
    static ENV: Arc<BTreeMap<String, String>>;
}

#[must_use]
pub fn env_from_context() -> Option<Arc<BTreeMap<String, String>>> {
    ENV.try_with(Arc::clone).ok()
}

pub struct HostBackend {
    tools: Arc<Registry>,
}

struct HostSandbox {
    env: Arc<BTreeMap<String, String>>,
}

impl HostBackend {
    #[must_use]
    pub fn new(tools: Arc<Registry>) -> Self {
        Self { tools }
    }
}

#[async_trait]
impl Backend for HostBackend {
    fn name(&self) -> &'static str {
        "host"
    }

    async fn boot(&self, request: &AllocRequest) -> Result<Handle, Error> {
        let id = format!("host-{}", &Uuid::new_v4().to_string()[..8]);
        Ok(Handle::new(
            id,
            HostSandbox {
                env: Arc::new(request.env.clone()),
            },
        ))
    }

    async fn exec(
        &self,
        handle: &Handle,
        tool: &str,
        input: &Value,
        timeout: Option<Duration>,
    ) -> Result<ExecResult, Error> {
        let sandbox = handle
            .state::<HostSandbox>()
            .ok_or(Error::ForeignHandle { backend: "host" })?;
        let Some(tool) = self.tools.get(tool) else {
            return Ok(ExecResult::error(format!("unknown tool: {tool}")));
        };
        let bytes = serde_json::to_vec(input).unwrap_or_else(|_| b"null".to_vec());
        let start = Instant::now();
        let token = CancellationToken::new();
        let run = async {
            let call = tool.execute(&token, &bytes);
            tokio::pin!(call);
            let sleep = tokio::time::sleep(timeout.unwrap_or(Duration::MAX));
            tokio::pin!(sleep);
            let mut expired = timeout.is_none();
            loop {
                tokio::select! {
                    biased;
                    () = &mut sleep, if !expired => {
                        expired = true;
                        token.cancel();
                    }
                    outcome = &mut call => break outcome,
                }
            }
        };
        let outcome = if sandbox.env.is_empty() {
            run.await
        } else {
            ENV.scope(Arc::clone(&sandbox.env), run).await
        };
        let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        Ok(match outcome {
            Ok(result) => ExecResult {
                content: result.content,
                is_error: result.is_error,
                duration_ms,
            },
            Err(err) => ExecResult {
                content: format!("tool error: {err}"),
                is_error: true,
                duration_ms,
            },
        })
    }

    async fn destroy(&self, _handle: &Handle) -> Result<(), Error> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use fb_agent::tools::{Tool, ToolError, ToolResult};
    use serde_json::json;

    use super::*;

    type Run = Box<dyn Fn(&[u8]) -> Result<ToolResult, ToolError> + Send + Sync>;

    struct Stub {
        name: &'static str,
        run: Run,
    }

    #[async_trait]
    impl Tool for Stub {
        fn name(&self) -> &str {
            self.name
        }

        async fn execute(
            &self,
            _ctx: &CancellationToken,
            input: &[u8],
        ) -> Result<ToolResult, ToolError> {
            (self.run)(input)
        }
    }

    fn backend(tools: Vec<Stub>) -> HostBackend {
        let mut registry = Registry::new();
        for tool in tools {
            registry.register(Arc::new(tool));
        }
        HostBackend::new(Arc::new(registry))
    }

    fn echo() -> Stub {
        Stub {
            name: "echo",
            run: Box::new(|input| Ok(ToolResult::ok(String::from_utf8_lossy(input)))),
        }
    }

    #[tokio::test]
    async fn a_tool_call_is_dispatched_by_name() {
        let backend = backend(vec![echo()]);
        let handle = backend.boot(&AllocRequest::default()).await.unwrap();
        let result = backend
            .exec(&handle, "echo", &json!("hi"), None)
            .await
            .unwrap();
        assert!(!result.is_error);
        assert_eq!(result.content, r#""hi""#);
    }

    #[tokio::test]
    async fn an_unknown_tool_is_an_error_result_not_an_err() {
        let backend = backend(vec![]);
        let handle = backend.boot(&AllocRequest::default()).await.unwrap();
        let result = backend
            .exec(&handle, "nope", &Value::Null, None)
            .await
            .unwrap();
        assert!(result.is_error);
        assert_eq!(result.content, "unknown tool: nope");
    }

    #[tokio::test]
    async fn a_failing_tool_is_an_error_result_not_an_err() {
        let backend = backend(vec![Stub {
            name: "boom",
            run: Box::new(|_| {
                Err(ToolError::InvalidInput(
                    serde_json::from_str::<Value>("{").unwrap_err(),
                ))
            }),
        }]);
        let handle = backend.boot(&AllocRequest::default()).await.unwrap();
        let result = backend
            .exec(&handle, "boom", &Value::Null, None)
            .await
            .unwrap();
        assert!(result.is_error);
        assert!(
            result.content.starts_with("tool error: "),
            "{}",
            result.content
        );
    }

    #[tokio::test]
    async fn the_env_of_the_request_reaches_the_tool_through_the_context_only() {
        let seen = Arc::new(Mutex::new(None));
        let sink = Arc::clone(&seen);
        let backend = backend(vec![Stub {
            name: "env",
            run: Box::new(move |_| {
                *sink.lock().unwrap() = env_from_context();
                Ok(ToolResult::ok("ok"))
            }),
        }]);
        let request = AllocRequest {
            env: BTreeMap::from([("FOO".to_owned(), "bar".to_owned())]),
            ..AllocRequest::default()
        };
        let handle = backend.boot(&request).await.unwrap();
        backend
            .exec(&handle, "env", &Value::Null, None)
            .await
            .unwrap();
        let seen = seen.lock().unwrap().clone().unwrap();
        assert_eq!(seen.get("FOO").map(String::as_str), Some("bar"));
        assert!(env_from_context().is_none());
        assert!(std::env::var("FOO").is_err());
    }

    #[tokio::test]
    async fn without_env_the_context_holds_none() {
        let seen = Arc::new(Mutex::new(Some(Arc::new(BTreeMap::new()))));
        let sink = Arc::clone(&seen);
        let backend = backend(vec![Stub {
            name: "env",
            run: Box::new(move |_| {
                *sink.lock().unwrap() = env_from_context();
                Ok(ToolResult::ok("ok"))
            }),
        }]);
        let handle = backend.boot(&AllocRequest::default()).await.unwrap();
        backend
            .exec(&handle, "env", &Value::Null, None)
            .await
            .unwrap();
        assert!(seen.lock().unwrap().is_none());
    }

    #[tokio::test]
    async fn a_handle_of_another_backend_is_refused() {
        let backend = backend(vec![echo()]);
        let foreign = Handle::new("x", 1_u8);
        let err = backend
            .exec(&foreign, "echo", &Value::Null, None)
            .await
            .unwrap_err();
        assert!(matches!(err, Error::ForeignHandle { backend: "host" }));
    }

    #[tokio::test]
    async fn a_host_sandbox_has_a_short_id_and_is_destroyed_for_free() {
        let backend = backend(vec![]);
        let handle = backend.boot(&AllocRequest::default()).await.unwrap();
        assert!(handle.id().starts_with("host-"));
        assert_eq!(handle.id().len(), "host-".len() + 8);
        backend.destroy(&handle).await.unwrap();
        backend.destroy(&handle).await.unwrap();
    }

    #[tokio::test]
    async fn the_token_is_cancelled_when_the_timeout_elapses() {
        struct Waits;

        #[async_trait]
        impl Tool for Waits {
            fn name(&self) -> &str {
                "wait"
            }

            async fn execute(
                &self,
                ctx: &CancellationToken,
                _input: &[u8],
            ) -> Result<ToolResult, ToolError> {
                ctx.cancelled().await;
                Ok(ToolResult::error("cancelled"))
            }
        }

        let mut registry = Registry::new();
        registry.register(Arc::new(Waits));
        let backend = HostBackend::new(Arc::new(registry));
        let handle = backend.boot(&AllocRequest::default()).await.unwrap();
        let result = backend
            .exec(
                &handle,
                "wait",
                &Value::Null,
                Some(Duration::from_millis(50)),
            )
            .await
            .unwrap();
        assert_eq!(result.content, "cancelled");
        assert!(result.is_error);
    }
}
