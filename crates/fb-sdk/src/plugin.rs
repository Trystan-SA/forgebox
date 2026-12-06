use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::Result;
use crate::provider::Model;

#[async_trait]
pub trait Plugin: Send + Sync {
    fn name(&self) -> &str;

    fn version(&self) -> &str;

    async fn init(&self, config: Map<String, Value>) -> Result<()>;

    async fn shutdown(&self) -> Result<()>;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginType {
    #[default]
    Provider,
    Channel,
    Tool,
    Storage,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginMeta {
    pub name: String,
    pub version: String,
    #[serde(rename = "type")]
    pub plugin_type: PluginType,
    pub builtin: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub provider_type: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<Model>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_meta_omits_empty_fields() {
        let meta = PluginMeta {
            name: "slack".into(),
            version: "1.0.0".into(),
            plugin_type: PluginType::Channel,
            builtin: true,
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(&meta).unwrap(),
            serde_json::json!({"name":"slack","version":"1.0.0","type":"channel","builtin":true})
        );
    }

    #[test]
    fn plugin_type_wire_values() {
        let cases = [
            (PluginType::Provider, "\"provider\""),
            (PluginType::Channel, "\"channel\""),
            (PluginType::Tool, "\"tool\""),
            (PluginType::Storage, "\"storage\""),
        ];
        for (ty, want) in cases {
            assert_eq!(serde_json::to_string(&ty).unwrap(), want);
        }
    }
}
