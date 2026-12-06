use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fb_agent::tools::bash::BashTool;
use fb_agent::tools::file_edit::FileEditTool;
use fb_agent::tools::file_read::FileReadTool;
use fb_agent::tools::file_write::FileWriteTool;
use fb_agent::tools::glob::GlobTool;
use fb_agent::tools::grep::GrepTool;
use fb_agent::tools::web_fetch::WebFetchTool;
use fb_agent::tools::{CancellationToken, Registry};

use crate::orchestrator::ExecResult;

tokio::task_local! {
    static ENV: Arc<HashMap<String, String>>;
}

pub fn env_from_context() -> Option<Arc<HashMap<String, String>>> {
    ENV.try_with(Arc::clone).ok()
}

pub struct LocalExecutor {
    tools: Registry,
}

impl LocalExecutor {
    pub fn new() -> Self {
        let mut tools = Registry::new();
        tools.register(Arc::new(BashTool));
        tools.register(Arc::new(FileReadTool));
        tools.register(Arc::new(FileWriteTool));
        tools.register(Arc::new(FileEditTool));
        tools.register(Arc::new(GlobTool));
        tools.register(Arc::new(GrepTool));
        tools.register(Arc::new(WebFetchTool));
        Self { tools }
    }

    #[cfg(test)]
    pub(crate) fn with_registry(tools: Registry) -> Self {
        Self { tools }
    }

    pub async fn execute(
        &self,
        tool_name: &str,
        input: &[u8],
        env: &HashMap<String, String>,
        timeout: Duration,
    ) -> ExecResult {
        let Some(tool) = self.tools.get(tool_name) else {
            return ExecResult {
                content: format!("unknown tool: {tool_name}"),
                is_error: true,
                duration_ms: 0,
            };
        };

        let start = Instant::now();
        let token = CancellationToken::new();
        let run = async {
            let fut = tool.execute(&token, input);
            tokio::pin!(fut);
            let sleep = tokio::time::sleep(timeout);
            tokio::pin!(sleep);
            let mut expired = false;
            loop {
                tokio::select! {
                    biased;
                    () = &mut sleep, if !expired => {
                        expired = true;
                        token.cancel();
                    }
                    res = &mut fut => break res,
                }
            }
        };
        let result = if env.is_empty() {
            run.await
        } else {
            ENV.scope(Arc::new(env.clone()), run).await
        };
        let duration_ms = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);

        match result {
            Err(err) => ExecResult {
                content: format!("tool error: {err}"),
                is_error: true,
                duration_ms,
            },
            Ok(res) => ExecResult {
                content: res.content,
                is_error: res.is_error,
                duration_ms,
            },
        }
    }
}

impl Default for LocalExecutor {
    fn default() -> Self {
        Self::new()
    }
}
