//! Tool trait and execution result types.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::Result;
use crate::plugin::Plugin;

/// Interface for tool implementations: the actions an agent can perform.
#[async_trait]
pub trait ToolPlugin: Plugin {
    /// JSON Schema definition shown to the LLM.
    fn schema(&self) -> ToolSchema;

    /// Runs the tool with the given JSON input. Dropping the future cancels it.
    async fn execute(&self, input: &Value) -> Result<ToolExecResult>;

    /// True if the input would not modify any state.
    fn is_read_only(&self, input: &Value) -> bool;

    /// True if the input could cause irreversible changes.
    fn is_destructive(&self, input: &Value) -> bool;
}

/// A tool described for the LLM.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolSchema {
    /// Tool name.
    pub name: String,
    /// Tool description.
    pub description: String,
    /// JSON Schema of the input.
    pub input_schema: Map<String, Value>,
}

/// The output of a tool execution.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolExecResult {
    /// Text output.
    pub content: String,
    /// True when the execution failed.
    pub is_error: bool,
    /// Optional structured data about the execution.
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub metadata: Map<String, Value>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn exec_result_omits_empty_metadata() {
        let r = ToolExecResult {
            content: "ok".into(),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            json!({"content":"ok","is_error":false})
        );
    }
}
