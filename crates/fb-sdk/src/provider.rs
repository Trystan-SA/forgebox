use std::fmt;

use async_trait::async_trait;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{Result, SharedError};
use crate::plugin::Plugin;
use crate::util::{is_zero_f64, is_zero_i64};

#[async_trait]
pub trait ProviderPlugin: Plugin {
    fn models(&self) -> Vec<Model>;

    async fn stream(&self, req: &CompletionRequest) -> Result<StreamResponse>;

    async fn complete(&self, req: &CompletionRequest) -> Result<CompletionResponse>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub max_input_tokens: i64,
    pub max_output_tokens: i64,
    pub supports_tools: bool,
    pub supports_vision: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompletionRequest {
    pub model: String,
    pub messages: Vec<Message>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolDef>,
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub max_tokens: i64,
    #[serde(skip_serializing_if = "is_zero_f64")]
    pub temperature: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub system_prompt: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompletionResponse {
    pub content: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    pub stop_reason: String,
    pub usage: Usage,
}

pub type EventStream = BoxStream<'static, StreamEvent>;

pub struct StreamResponse {
    pub events: EventStream,
}

impl StreamResponse {
    pub fn new(events: EventStream) -> Self {
        Self { events }
    }
}

impl fmt::Debug for StreamResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamResponse").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamEvent {
    #[serde(rename = "type")]
    pub event_type: StreamEventType,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub delta: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call: Option<ToolCall>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    #[serde(skip)]
    pub error: Option<SharedError>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamEventType {
    #[default]
    TextDelta,
    ToolCall,
    Done,
    Error,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Message {
    pub role: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub content: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_results: Vec<ToolResult>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub input: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolResult {
    pub tool_call_id: String,
    pub content: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub input_schema: Map<String, Value>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub total_tokens: i64,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn completion_request_omitempty() {
        let req = CompletionRequest {
            model: "m".into(),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({"model":"m","messages":[]})
        );
    }

    #[test]
    fn stream_event_wire_format() {
        let ev = StreamEvent {
            event_type: StreamEventType::ToolCall,
            tool_call: Some(ToolCall {
                id: "1".into(),
                name: "bash".into(),
                input: json!({"cmd":"ls"}),
            }),
            error: Some(std::sync::Arc::new(crate::Error::other("hidden"))),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(&ev).unwrap(),
            json!({"type":"tool_call","tool_call":{"id":"1","name":"bash","input":{"cmd":"ls"}}})
        );
    }

    #[test]
    fn event_type_wire_values() {
        let cases = [
            (StreamEventType::TextDelta, "text_delta"),
            (StreamEventType::ToolCall, "tool_call"),
            (StreamEventType::Done, "done"),
            (StreamEventType::Error, "error"),
        ];
        for (ty, want) in cases {
            assert_eq!(serde_json::to_value(ty).unwrap(), json!(want));
        }
    }

    #[test]
    fn message_omits_empty() {
        let m = Message {
            role: "user".into(),
            ..Default::default()
        };
        assert_eq!(serde_json::to_value(&m).unwrap(), json!({"role":"user"}));
    }
}
