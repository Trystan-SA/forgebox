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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolResult {
    pub content: String,
    pub is_error: bool,
}

impl ToolResult {
    pub fn ok(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: false,
        }
    }

    pub fn error(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: true,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("invalid input: {0}")]
    InvalidInput(#[source] serde_json::Error),
    #[error("internal error: {0}")]
    Join(#[source] tokio::task::JoinError),
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn name(&self) -> &str;

    async fn execute(&self, ctx: &CancellationToken, input: &[u8])
    -> Result<ToolResult, ToolError>;
}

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
