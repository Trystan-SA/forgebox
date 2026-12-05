//! `file_edit` tool: exact, unique string replacement in a file.

use async_trait::async_trait;
use memchr::memmem;
use serde::Deserialize;

use super::file_write::write_file;
use super::gofs::path_error;
use super::{CancellationToken, Tool, ToolError, ToolResult, parse_input};

/// Performs exact string replacement in files.
#[derive(Debug, Default, Clone, Copy)]
pub struct FileEditTool;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Input {
    path: String,
    old_string: String,
    new_string: String,
}

#[async_trait]
impl Tool for FileEditTool {
    fn name(&self) -> &str {
        "file_edit"
    }

    async fn execute(
        &self,
        _ctx: &CancellationToken,
        input: &[u8],
    ) -> Result<ToolResult, ToolError> {
        let input: Input = parse_input(input)?;
        if input.path.is_empty() || input.old_string.is_empty() {
            return Ok(ToolResult::error("path and old_string are required"));
        }
        if input.old_string == input.new_string {
            return Ok(ToolResult::error("old_string and new_string must differ"));
        }

        let content = match tokio::fs::read(&input.path).await {
            Ok(content) => content,
            Err(err) => {
                let op = if err.raw_os_error() == Some(21) {
                    "read"
                } else {
                    "open"
                };
                return Ok(ToolResult::error(format!(
                    "cannot read file: {}",
                    path_error(op, &input.path, &err)
                )));
            }
        };

        let finder = memmem::Finder::new(input.old_string.as_bytes());
        let positions: Vec<usize> = finder.find_iter(&content).collect();
        let first = match positions.as_slice() {
            [] => return Ok(ToolResult::error("old_string not found in file")),
            [first] => *first,
            many => {
                return Ok(ToolResult::error(format!(
                    "old_string matches {} locations \u{2014} provide more context to make it unique",
                    many.len()
                )));
            }
        };

        let mut edited = Vec::with_capacity(content.len() + input.new_string.len());
        edited.extend_from_slice(&content[..first]);
        edited.extend_from_slice(input.new_string.as_bytes());
        edited.extend_from_slice(&content[first + input.old_string.len()..]);
        if let Err(err) = write_file(&input.path, &edited).await {
            return Ok(ToolResult::error(format!(
                "write error: {}",
                path_error("open", &input.path, &err)
            )));
        }
        Ok(ToolResult::ok(format!(
            "edited {} (1 replacement)",
            input.path
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn run(input: serde_json::Value) -> ToolResult {
        FileEditTool
            .execute(&CancellationToken::new(), input.to_string().as_bytes())
            .await
            .expect("execute")
    }

    #[test]
    fn name() {
        assert_eq!(FileEditTool.name(), "file_edit");
    }

    #[tokio::test]
    async fn invalid_json_is_hard_error() {
        let res = FileEditTool
            .execute(&CancellationToken::new(), b"{bad")
            .await;
        assert!(res.is_err());
    }

    #[tokio::test]
    async fn validation_errors() {
        let cases = [
            (
                "missing path",
                serde_json::json!({"old_string": "x", "new_string": "y"}),
                "required",
            ),
            (
                "missing old_string",
                serde_json::json!({"path": "/some/file", "old_string": "", "new_string": "y"}),
                "path and old_string are required",
            ),
            (
                "old equals new",
                serde_json::json!({"path": "/some/file", "old_string": "abc", "new_string": "abc"}),
                "must differ",
            ),
            (
                "file not found",
                serde_json::json!({"path": "/nonexistent/file.txt", "old_string": "foo", "new_string": "bar"}),
                "cannot read file: open /nonexistent/file.txt: no such file or directory",
            ),
        ];
        for (name, input, want) in cases {
            let res = run(input).await;
            assert!(res.is_error, "{name}");
            assert!(res.content.contains(want), "{name}: {}", res.content);
        }
    }

    #[tokio::test]
    async fn edit_cases() {
        struct Case {
            name: &'static str,
            content: &'static str,
            old: &'static str,
            new: &'static str,
            want_error: Option<&'static str>,
            want_file: &'static str,
        }
        let cases = [
            Case {
                name: "not found",
                content: "hello world",
                old: "notpresent",
                new: "replacement",
                want_error: Some("old_string not found in file"),
                want_file: "hello world",
            },
            Case {
                name: "multiple matches",
                content: "foo bar foo",
                old: "foo",
                new: "baz",
                want_error: Some(
                    "old_string matches 2 locations \u{2014} provide more context to make it unique",
                ),
                want_file: "foo bar foo",
            },
            Case {
                name: "success",
                content: "hello world",
                old: "world",
                new: "Go",
                want_error: None,
                want_file: "hello Go",
            },
            Case {
                name: "deletion",
                content: "a-b-c",
                old: "-b",
                new: "",
                want_error: None,
                want_file: "a-c",
            },
        ];
        let dir = tempfile::tempdir().expect("tempdir");
        for case in cases {
            let path = dir.path().join("test.txt");
            std::fs::write(&path, case.content).expect("seed");
            let res = run(serde_json::json!({
                "path": path, "old_string": case.old, "new_string": case.new
            }))
            .await;
            match case.want_error {
                Some(want) => {
                    assert!(res.is_error, "{}", case.name);
                    assert_eq!(res.content, want, "{}", case.name);
                }
                None => {
                    assert!(!res.is_error, "{}", case.name);
                    assert_eq!(
                        res.content,
                        format!("edited {} (1 replacement)", path.display())
                    );
                }
            }
            assert_eq!(
                std::fs::read_to_string(&path).expect("read"),
                case.want_file,
                "{}",
                case.name
            );
        }
    }
}
