//! Messaging channel trait and message types.

use std::sync::Arc;

use async_trait::async_trait;
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::Result;
use crate::plugin::Plugin;

/// Handler invoked for every inbound message.
pub type MessageHandler =
    Arc<dyn Fn(InboundMessage) -> BoxFuture<'static, Result<()>> + Send + Sync>;

/// Interface for messaging platform integrations (Slack, Discord, Teams, Telegram).
#[async_trait]
pub trait ChannelPlugin: Plugin {
    /// Listens for inbound messages and dispatches them to `handler`. Runs
    /// until the future is dropped (Go: until the context is canceled).
    async fn listen(&self, handler: MessageHandler) -> Result<()>;

    /// Delivers an outbound message.
    async fn send(&self, msg: &OutboundMessage) -> Result<()>;
}

/// A message received from a messaging platform.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InboundMessage {
    /// Channel plugin that received this message.
    pub channel_name: String,
    /// Platform-specific channel/room id.
    pub channel_id: String,
    /// Platform-specific user id.
    pub user_id: String,
    /// User display name.
    pub user_name: String,
    /// Message content.
    pub text: String,
    /// Thread grouping id.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub thread_id: String,
    /// Platform-specific extra data.
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub metadata: Map<String, Value>,
}

/// A message to send to a messaging platform.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutboundMessage {
    /// Target channel plugin.
    pub channel_name: String,
    /// Platform-specific channel/room id.
    pub channel_id: String,
    /// Thread grouping id.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub thread_id: String,
    /// Message text.
    pub text: String,
    /// Rich formatting (Slack blocks, Discord embeds, ...).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<Value>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn outbound_omits_empty() {
        let m = OutboundMessage {
            channel_name: "slack".into(),
            channel_id: "C1".into(),
            text: "hi".into(),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(&m).unwrap(),
            json!({"channel_name":"slack","channel_id":"C1","text":"hi"})
        );
    }

    #[test]
    fn inbound_roundtrip() {
        let m = InboundMessage {
            channel_name: "slack".into(),
            thread_id: "t".into(),
            metadata: json!({"a":1}).as_object().cloned().unwrap_or_default(),
            ..Default::default()
        };
        let back: InboundMessage =
            serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
    }
}
