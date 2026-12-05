//! Real-time events and cost totals of a run.

use fb_sdk::{ToolCall, ToolResult};
use serde::{Deserialize, Serialize};

/// Kind of a streaming event (4.1.3, 5.4.0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventType {
    /// Text of an LLM response.
    Text,
    /// The LLM asked for a tool.
    ToolCall,
    /// A tool ran.
    ToolResult,
    /// Declared by the Go engine, never emitted.
    Error,
    /// Declared by the Go engine, never emitted.
    Done,
    /// A destructive call waits for a person.
    ToolPendingApproval,
    /// The person answered, or the wait timed out.
    ToolApprovalResolved,
}

/// A streaming event emitted during a run. Notifications, not the record:
/// the journal is the record (specs 15.2.7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Kind of event (JSON key `type`).
    #[serde(rename = "type")]
    pub event_type: EventType,
    /// Text of a `text` event.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Call of a `tool_call` or `tool_pending_approval` event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call: Option<ToolCall>,
    /// Result of a `tool_result` event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<ToolResult>,
    /// Message of an `error` event.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// Id of the human decision, for the two approval events.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub approval_id: String,
    /// The decision, for `tool_approval_resolved`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub approved: bool,
}

impl Event {
    pub(crate) fn new(event_type: EventType) -> Self {
        Self {
            event_type,
            text: String::new(),
            tool_call: None,
            result: None,
            error: String::new(),
            approval_id: String::new(),
            approved: false,
        }
    }
}

/// Token usage and monetary cost of a run, derived from its steps.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    /// Input tokens.
    pub input_tokens: i64,
    /// Output tokens.
    pub output_tokens: i64,
    /// Cost. The Go engine never priced a run; neither does this one yet.
    pub total_cost: f64,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn event_wire_format_matches_go() {
        let mut ev = Event::new(EventType::ToolPendingApproval);
        ev.approval_id = "abc".into();
        ev.tool_call = Some(ToolCall {
            id: "1".into(),
            name: "bash".into(),
            input: json!({}),
        });
        assert_eq!(
            serde_json::to_value(&ev).unwrap(),
            json!({
                "type": "tool_pending_approval",
                "tool_call": {"id": "1", "name": "bash", "input": {}},
                "approval_id": "abc",
            })
        );
        let text = Event {
            text: "hi".into(),
            ..Event::new(EventType::Text)
        };
        assert_eq!(
            serde_json::to_value(&text).unwrap(),
            json!({"type": "text", "text": "hi"})
        );
    }

    #[test]
    fn cost_wire_format_matches_go() {
        let cost = Cost {
            input_tokens: 1,
            output_tokens: 2,
            total_cost: 0.0,
        };
        assert_eq!(
            serde_json::to_value(cost).unwrap(),
            json!({"input_tokens": 1, "output_tokens": 2, "total_cost": 0.0})
        );
    }
}
