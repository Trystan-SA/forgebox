//! LLM provider trait and the completion record types.

use std::fmt;

use async_trait::async_trait;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{Result, SharedError};
use crate::plugin::Plugin;
use crate::util::{is_zero_f64, is_zero_i64};

/// Interface for LLM provider integrations.
#[async_trait]
pub trait ProviderPlugin: Plugin {
    /// Models this provider supports.
    fn models(&self) -> Vec<Model>;

    /// Sends a request and returns a streaming response. Dropping the stream
    /// cancels the call.
    async fn stream(&self, req: &CompletionRequest) -> Result<StreamResponse>;

    /// Sends a request and returns the full response. Dropping the future
    /// cancels the call.
    async fn complete(&self, req: &CompletionRequest) -> Result<CompletionResponse>;
}

/// An LLM model available from a provider.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Model {
    /// Model id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Context window size in tokens.
    pub max_input_tokens: i64,
    /// Maximum output tokens.
    pub max_output_tokens: i64,
    /// Tool-use support.
    pub supports_tools: bool,
    /// Vision support.
    pub supports_vision: bool,
}

/// A request to an LLM provider.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompletionRequest {
    /// Model id.
    pub model: String,
    /// Conversation so far.
    pub messages: Vec<Message>,
    /// Tools offered to the model.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolDef>,
    /// Output token cap; 0 means provider default.
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub max_tokens: i64,
    /// Sampling temperature; 0 means provider default.
    #[serde(skip_serializing_if = "is_zero_f64")]
    pub temperature: f64,
    /// System prompt.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub system_prompt: String,
}

/// The full result of an LLM call.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompletionResponse {
    /// Text content.
    pub content: String,
    /// Tool invocations requested by the model.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    /// Why generation stopped.
    pub stop_reason: String,
    /// Token usage.
    pub usage: Usage,
}

/// Stream of events from an LLM call. Dropping it cancels the call.
pub type EventStream = BoxStream<'static, StreamEvent>;

/// Streaming response; read `events` until it ends.
pub struct StreamResponse {
    /// The event stream.
    pub events: EventStream,
}

impl StreamResponse {
    /// Wraps an event stream.
    pub fn new(events: EventStream) -> Self {
        Self { events }
    }
}

impl fmt::Debug for StreamResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamResponse").finish_non_exhaustive()
    }
}

/// A single event in a streaming LLM response.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamEvent {
    /// Event kind (JSON key `type`).
    #[serde(rename = "type")]
    pub event_type: StreamEventType,
    /// Text delta.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub delta: String,
    /// Completed tool call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call: Option<ToolCall>,
    /// Final usage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    /// Failure carried by an `Error` event; never serialized.
    #[serde(skip)]
    pub error: Option<SharedError>,
}

/// Kind of a streaming event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamEventType {
    /// Incremental text.
    #[default]
    TextDelta,
    /// A tool call.
    ToolCall,
    /// Stream finished.
    Done,
    /// Stream failed.
    Error,
}

/// A conversation message.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Message {
    /// "user", "assistant" or "system".
    pub role: String,
    /// Text content.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub content: String,
    /// Tool calls made by the assistant.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    /// Tool results returned to the model.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_results: Vec<ToolResult>,
}

/// An LLM's request to invoke a tool.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolCall {
    /// Call id.
    pub id: String,
    /// Tool name.
    pub name: String,
    /// Raw JSON input.
    pub input: Value,
}

/// The output of a tool execution, as sent back to the LLM.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolResult {
    /// Id of the call this answers.
    pub tool_call_id: String,
    /// Output text.
    pub content: String,
    /// True when the tool failed.
    pub is_error: bool,
}

/// A tool's schema as shown to the LLM.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolDef {
    /// Tool name.
    pub name: String,
    /// Tool description.
    pub description: String,
    /// JSON Schema of the input.
    pub input_schema: Map<String, Value>,
}

/// Token consumption of a completion.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    /// Input tokens.
    pub input_tokens: i64,
    /// Output tokens.
    pub output_tokens: i64,
    /// Total tokens.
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
