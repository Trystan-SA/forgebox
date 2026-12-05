//! Conversions between record fields and column values.

use fb_sdk::{
    AppStatus, DreamProposalStatus, TaskStatus,
    provider::{ToolCall, ToolResult},
};
use serde::{Serialize, de::DeserializeOwned};

use crate::error::{Error, Result};

/// Formats an embedding as pgvector's text form, `[1,2.5,3]` (same output as
/// `pgvector.Vector.String()` in the Go code).
pub(crate) fn vector_literal(vec: &[f32]) -> Result<String> {
    let mut out = String::with_capacity(vec.len() * 8 + 2);
    out.push('[');
    for (i, v) in vec.iter().enumerate() {
        if !v.is_finite() {
            return Err(Error::data(
                "embedding",
                format!("component {i} is not finite"),
            ));
        }
        if i > 0 {
            out.push(',');
        }
        out.push_str(&v.to_string());
    }
    out.push(']');
    Ok(out)
}

/// Encodes a list column the way Go's `json.Marshal` does: an empty (nil)
/// list is the JSON `null`.
pub(crate) fn encode_list<T: Serialize>(context: &'static str, items: &[T]) -> Result<String> {
    if items.is_empty() {
        return Ok("null".to_owned());
    }
    serde_json::to_string(items).map_err(Error::json(context))
}

/// Decodes a list column; SQL NULL, `null` and an empty string are an empty
/// list. Malformed content is an error.
pub(crate) fn decode_list<T: DeserializeOwned>(
    context: &'static str,
    raw: Option<&str>,
) -> Result<Vec<T>> {
    match raw.map(str::trim) {
        None | Some("" | "null") => Ok(Vec::new()),
        Some(text) => serde_json::from_str(text).map_err(Error::json(context)),
    }
}

pub(crate) fn encode_tool_calls(calls: &[ToolCall]) -> Result<String> {
    encode_list("encode tool calls", calls)
}

pub(crate) fn encode_tool_results(results: &[ToolResult]) -> Result<String> {
    encode_list("encode tool results", results)
}

pub(crate) fn parse_task_status(raw: &str) -> Result<TaskStatus> {
    Ok(match raw {
        "pending" => TaskStatus::Pending,
        "running" => TaskStatus::Running,
        "completed" => TaskStatus::Completed,
        "failed" => TaskStatus::Failed,
        "canceled" => TaskStatus::Cancelled,
        "interrupted" => TaskStatus::Interrupted,
        other => {
            return Err(Error::data(
                "task status",
                format!("unknown value {other:?}"),
            ));
        }
    })
}

pub(crate) fn parse_app_status(raw: &str) -> Result<AppStatus> {
    Ok(match raw {
        "draft" => AppStatus::Draft,
        "deploying" => AppStatus::Deploying,
        "running" => AppStatus::Running,
        "stopped" => AppStatus::Stopped,
        "error" => AppStatus::Error,
        other => {
            return Err(Error::data(
                "app status",
                format!("unknown value {other:?}"),
            ));
        }
    })
}

pub(crate) fn parse_dream_status(raw: &str) -> Result<DreamProposalStatus> {
    Ok(match raw {
        "pending" => DreamProposalStatus::Pending,
        "approved" => DreamProposalStatus::Approved,
        "rejected" => DreamProposalStatus::Rejected,
        other => {
            return Err(Error::data(
                "dream proposal status",
                format!("unknown value {other:?}"),
            ));
        }
    })
}

/// Converts an `INTEGER` column read into the wider record field type.
pub(crate) fn narrow(context: &'static str, value: i64) -> Result<i32> {
    i32::try_from(value).map_err(|_| Error::data(context, format!("{value} does not fit INTEGER")))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn vector_literal_matches_pgvector_text() {
        let cases: [(&[f32], &str); 4] = [
            (&[], "[]"),
            (&[1.0], "[1]"),
            (&[0.5, -2.0, 3.25], "[0.5,-2,3.25]"),
            (&[0.1], "[0.1]"),
        ];
        for (input, want) in cases {
            assert_eq!(vector_literal(input).unwrap(), want);
        }
    }

    #[test]
    fn vector_literal_rejects_non_finite() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(vector_literal(&[1.0, bad]).is_err());
        }
    }

    #[test]
    fn empty_lists_encode_as_json_null_like_go() {
        assert_eq!(encode_tool_calls(&[]).unwrap(), "null");
        assert_eq!(encode_tool_results(&[]).unwrap(), "null");
    }

    #[test]
    fn tool_calls_round_trip() {
        let calls = vec![ToolCall {
            id: "c1".into(),
            name: "bash".into(),
            input: json!({"cmd": "ls"}),
        }];
        let text = encode_tool_calls(&calls).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&text).unwrap(),
            json!([{"id": "c1", "name": "bash", "input": {"cmd": "ls"}}])
        );
        let back: Vec<ToolCall> = decode_list("t", Some(&text)).unwrap();
        assert_eq!(back, calls);
    }

    #[test]
    fn decode_list_accepts_go_null_forms() {
        for raw in [None, Some(""), Some("null"), Some(" null ")] {
            assert!(decode_list::<ToolCall>("t", raw).unwrap().is_empty());
        }
        assert!(decode_list::<ToolCall>("t", Some("{bad")).is_err());
    }

    #[test]
    fn statuses_round_trip_and_reject_unknown() {
        for s in [
            TaskStatus::Pending,
            TaskStatus::Running,
            TaskStatus::Completed,
            TaskStatus::Failed,
            TaskStatus::Cancelled,
            TaskStatus::Interrupted,
        ] {
            assert_eq!(parse_task_status(s.as_str()).unwrap(), s);
        }
        for s in [
            AppStatus::Draft,
            AppStatus::Deploying,
            AppStatus::Running,
            AppStatus::Stopped,
            AppStatus::Error,
        ] {
            assert_eq!(parse_app_status(s.as_str()).unwrap(), s);
        }
        for s in [
            DreamProposalStatus::Pending,
            DreamProposalStatus::Approved,
            DreamProposalStatus::Rejected,
        ] {
            assert_eq!(parse_dream_status(s.as_str()).unwrap(), s);
        }
        assert!(parse_task_status("cancelled").is_err());
        assert!(parse_app_status("").is_err());
        assert!(parse_dream_status("x").is_err());
    }

    #[test]
    fn narrow_checks_range() {
        assert_eq!(narrow("t", 5).unwrap(), 5);
        assert!(narrow("t", i64::from(i32::MAX) + 1).is_err());
    }
}
