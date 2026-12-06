use fb_sdk::{ToolCall, ToolResult};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventType {
    Text,
    ToolCall,
    ToolResult,
    Error,
    Done,
    ToolPendingApproval,
    ToolApprovalResolved,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    #[serde(rename = "type")]
    pub event_type: EventType,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call: Option<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<ToolResult>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub approval_id: String,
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    pub input_tokens: i64,
    pub output_tokens: i64,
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
