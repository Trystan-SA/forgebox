use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::Result;
use crate::plugin::Plugin;

#[async_trait]
pub trait ToolPlugin: Plugin {
    fn schema(&self) -> ToolSchema;

    async fn execute(&self, input: &Value) -> Result<ToolExecResult>;

    fn is_read_only(&self, input: &Value) -> bool;

    fn is_destructive(&self, input: &Value) -> bool;
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolSchema {
    pub name: String,
    pub description: String,
    pub input_schema: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolExecResult {
    pub content: String,
    pub is_error: bool,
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
