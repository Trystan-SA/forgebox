//! Anthropic `/v1/messages` wire types.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::util::null_default;

/// JSON payload sent to `/v1/messages`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Request {
    /// Model id.
    pub model: String,
    /// Conversation messages (no system messages).
    pub messages: Vec<Message>,
    /// Top-level system prompt.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub system: String,
    /// Output token cap.
    pub max_tokens: i64,
    /// Tool definitions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<Tool>,
    /// Streaming flag.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stream: bool,
    /// Ad-hoc fields for the gate hook; never sent on the wire.
    #[serde(skip)]
    pub extras: Map<String, Value>,
}

/// One item of the `messages` array. `content` is raw JSON (a string or an
/// array of content blocks).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Message {
    /// "user" or "assistant".
    pub role: String,
    /// JSON content.
    pub content: Value,
}

/// A tool definition.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tool {
    /// Tool name.
    pub name: String,
    /// Tool description.
    pub description: String,
    /// JSON Schema of the input.
    pub input_schema: Map<String, Value>,
}

/// Non-streaming `/v1/messages` response.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Response {
    /// Message id.
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    /// Object type.
    #[serde(rename = "type")]
    #[serde(deserialize_with = "null_default")]
    pub kind: String,
    /// Author role.
    #[serde(deserialize_with = "null_default")]
    pub role: String,
    /// Content blocks.
    #[serde(deserialize_with = "null_default")]
    pub content: Vec<ContentBlock>,
    /// Model that answered.
    #[serde(deserialize_with = "null_default")]
    pub model: String,
    /// Why generation stopped.
    #[serde(deserialize_with = "null_default")]
    pub stop_reason: String,
    /// Token counts.
    #[serde(deserialize_with = "null_default")]
    pub usage: ResponseUsage,
}

/// One item of the response `content` array.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContentBlock {
    /// Block type ("text", "tool_use", ...).
    #[serde(rename = "type")]
    #[serde(deserialize_with = "null_default")]
    pub kind: String,
    /// Text of a text block.
    #[serde(deserialize_with = "null_default")]
    pub text: String,
    /// Id of a tool_use block.
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    /// Name of a tool_use block.
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    /// Input of a tool_use block.
    pub input: Value,
}

/// Token counts of a response.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResponseUsage {
    /// Input tokens.
    #[serde(deserialize_with = "null_default")]
    pub input_tokens: i64,
    /// Output tokens.
    #[serde(deserialize_with = "null_default")]
    pub output_tokens: i64,
}
