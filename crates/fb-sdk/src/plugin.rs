//! Base plugin trait and plugin metadata.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::Result;
use crate::provider::Model;

/// Base trait every ForgeBox plugin implements.
///
/// Methods take `&self`; plugins that need mutable state use interior
/// mutability so they can be shared as `Arc<dyn ...>`.
#[async_trait]
pub trait Plugin: Send + Sync {
    /// Unique identifier of this plugin (e.g. "anthropic", "slack").
    fn name(&self) -> &str;

    /// Semver version of this plugin.
    fn version(&self) -> &str;

    /// Initializes the plugin. Called once at startup; an error prevents loading.
    async fn init(&self, config: Map<String, Value>) -> Result<()>;

    /// Gracefully stops the plugin and releases resources.
    async fn shutdown(&self) -> Result<()>;
}

/// Kind of a plugin.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginType {
    /// LLM provider.
    #[default]
    Provider,
    /// Messaging channel.
    Channel,
    /// Agent tool.
    Tool,
    /// Storage backend.
    Storage,
}

/// Metadata about a loaded plugin.
///
/// `id` is set for DB-backed entries and empty for built-ins.
/// `provider_type` identifies the implementation for DB-backed providers whose
/// `name` is a user-supplied label. `models` is filled for providers only.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginMeta {
    /// Plugin name.
    pub name: String,
    /// Plugin version.
    pub version: String,
    /// Plugin kind (JSON key `type`).
    #[serde(rename = "type")]
    pub plugin_type: PluginType,
    /// True for built-in plugins.
    pub builtin: bool,
    /// DB id of a DB-backed entry.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Implementation type of a DB-backed provider.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub provider_type: String,
    /// Models, in preferred display order (providers only).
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
