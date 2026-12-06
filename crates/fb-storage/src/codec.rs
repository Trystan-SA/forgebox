use fb_sdk::{
    AppStatus, TaskStatus,
    provider::{ToolCall, ToolResult},
};
use serde::{Serialize, de::DeserializeOwned};

use crate::error::{Error, Result};

pub(crate) fn encode_list<T: Serialize>(context: &'static str, items: &[T]) -> Result<String> {
    if items.is_empty() {
        return Ok("null".to_owned());
    }
    serde_json::to_string(items).map_err(Error::json(context))
}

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

pub(crate) fn narrow(context: &'static str, value: i64) -> Result<i32> {
    i32::try_from(value).map_err(|_| Error::data(context, format!("{value} does not fit INTEGER")))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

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
        assert!(parse_task_status("cancelled").is_err());
        assert!(parse_app_status("").is_err());
    }

    #[test]
    fn narrow_checks_range() {
        assert_eq!(narrow("t", 5).unwrap(), 5);
        assert!(narrow("t", i64::from(i32::MAX) + 1).is_err());
    }
}
