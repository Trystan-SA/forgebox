use std::sync::Arc;

use async_trait::async_trait;
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::Result;
use crate::plugin::Plugin;

pub type MessageHandler =
    Arc<dyn Fn(InboundMessage) -> BoxFuture<'static, Result<()>> + Send + Sync>;

#[async_trait]
pub trait ChannelPlugin: Plugin {
    async fn listen(&self, handler: MessageHandler) -> Result<()>;

    async fn send(&self, msg: &OutboundMessage) -> Result<()>;
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InboundMessage {
    pub channel_name: String,
    pub channel_id: String,
    pub user_id: String,
    pub user_name: String,
    pub text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub thread_id: String,
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub metadata: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutboundMessage {
    pub channel_name: String,
    pub channel_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub thread_id: String,
    pub text: String,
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
