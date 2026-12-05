//! Tool implementations that run inside the VM, plus the [`Tool`] trait and [`Registry`].

use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub use tokio_util::sync::CancellationToken;

pub mod agent_crud;
pub mod bash;
pub mod file_edit;
pub mod file_read;
pub mod file_write;
pub mod glob;
mod gofs;
pub mod grep;
mod http;
pub mod providers;
mod registry;
pub mod web_fetch;

pub use registry::Registry;

/// Output of a tool execution.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolResult {
    /// Text returned to the LLM.
    pub content: String,
    /// Whether the content describes a failure.
    pub is_error: bool,
}

impl ToolResult {
    /// A successful result.
    pub fn ok(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: false,
        }
    }

    /// A failed result (reported to the LLM, not a transport error).
    pub fn error(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: true,
        }
    }
}

/// Hard failure of a tool (as opposed to an error [`ToolResult`]).
#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    /// The input is not valid JSON for the tool.
    #[error("invalid input: {0}")]
    InvalidInput(#[source] serde_json::Error),
    /// A blocking task panicked or was cancelled.
    #[error("internal error: {0}")]
    Join(#[source] tokio::task::JoinError),
}

/// An in-VM tool implementation.
///
/// `ctx` is cancelled when the request timeout expires or the agent shuts down;
/// `input` is the raw JSON document received from the LLM.
#[async_trait]
pub trait Tool: Send + Sync {
    /// Tool identifier used in requests.
    fn name(&self) -> &str;

    /// Runs the tool.
    async fn execute(&self, ctx: &CancellationToken, input: &[u8])
    -> Result<ToolResult, ToolError>;
}

/// Builds a registry holding the 14 built-in tools.
pub fn default_registry() -> Registry {
    let mut registry = Registry::new();
    let tools: Vec<Arc<dyn Tool>> = vec![
        Arc::new(bash::BashTool),
        Arc::new(file_read::FileReadTool),
        Arc::new(file_write::FileWriteTool),
        Arc::new(file_edit::FileEditTool),
        Arc::new(glob::GlobTool),
        Arc::new(grep::GrepTool),
        Arc::new(web_fetch::WebFetchTool),
        Arc::new(agent_crud::ListAgentsTool::default()),
        Arc::new(agent_crud::GetAgentTool::default()),
        Arc::new(agent_crud::CreateAgentTool::default()),
        Arc::new(agent_crud::UpdateAgentTool::default()),
        Arc::new(agent_crud::DeleteAgentTool::default()),
        Arc::new(providers::ListProvidersTool::default()),
        Arc::new(providers::ListModelsForProviderTool::default()),
    ];
    for tool in tools {
        registry.register(tool);
    }
    registry
}

/// Parses tool input like Go's `json.Unmarshal` into a struct: JSON `null` is a no-op.
pub(crate) fn parse_input<T: DeserializeOwned>(input: &[u8]) -> Result<T, ToolError> {
    let bytes = if input.trim_ascii() == b"null" {
        b"{}"
    } else {
        input
    };
    serde_json::from_slice(bytes).map_err(ToolError::InvalidInput)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_registry_has_all_tools() {
        let registry = default_registry();
        let mut names: Vec<String> = registry
            .list()
            .iter()
            .map(|t| t.name().to_string())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "bash",
                "create_agent",
                "delete_agent",
                "file_edit",
                "file_read",
                "file_write",
                "get_agent",
                "glob",
                "grep",
                "list_agents",
                "list_models_for_provider",
                "list_providers",
                "update_agent",
                "web_fetch",
            ]
        );
    }
}
