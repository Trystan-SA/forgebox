//! `file_read` tool: reads a file with line numbers, optional offset and limit.

use async_trait::async_trait;
use serde::Deserialize;
use tokio::fs::File;
use tokio::io::{AsyncBufReadExt, BufReader};

use super::gofs::path_error;
use super::{CancellationToken, Tool, ToolError, ToolResult, parse_input};

/// Go's `bufio.MaxScanTokenSize`: a line of this many bytes or more cannot be scanned.
const MAX_LINE: usize = 64 * 1024;
const DEFAULT_LIMIT: i64 = 2000;

/// Reads files with optional offset and limit.
#[derive(Debug, Default, Clone, Copy)]
pub struct FileReadTool;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Input {
    path: String,
    /// Line number to start from (0-based: lines numbered up to `offset` are skipped).
    offset: i64,
    /// Maximum number of lines to read.
    limit: i64,
}

enum ScanError {
    TooLong,
    Io(std::io::Error),
}

/// Reads the next line like `bufio.ScanLines`: strips `\n` and one trailing `\r`.
async fn next_line(reader: &mut BufReader<File>) -> Result<Option<Vec<u8>>, ScanError> {
    let mut line = Vec::new();
    let n = reader
        .read_until(b'\n', &mut line)
        .await
        .map_err(ScanError::Io)?;
    if n == 0 {
        return Ok(None);
    }
    if line.last() == Some(&b'\n') {
        line.pop();
    }
    if line.len() >= MAX_LINE {
        return Err(ScanError::TooLong);
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(Some(line))
}

#[async_trait]
impl Tool for FileReadTool {
    fn name(&self) -> &str {
        "file_read"
    }

    async fn execute(
        &self,
        _ctx: &CancellationToken,
        input: &[u8],
    ) -> Result<ToolResult, ToolError> {
        let mut input: Input = parse_input(input)?;
        if input.path.is_empty() {
            return Ok(ToolResult::error("path is required"));
        }
        let file = match File::open(&input.path).await {
            Ok(file) => file,
            Err(err) => {
                return Ok(ToolResult::error(format!(
                    "cannot open file: {}",
                    path_error("open", &input.path, &err)
                )));
            }
        };
        if input.limit == 0 {
            input.limit = DEFAULT_LIMIT;
        }

        let mut reader = BufReader::new(file);
        let mut lines: Vec<String> = Vec::new();
        let mut line_num: i64 = 0;
        loop {
            let line = match next_line(&mut reader).await {
                Ok(Some(line)) => line,
                Ok(None) => break,
                Err(ScanError::TooLong) => {
                    return Ok(ToolResult::error(
                        "read error: bufio.Scanner: token too long",
                    ));
                }
                Err(ScanError::Io(err)) => {
                    return Ok(ToolResult::error(format!(
                        "read error: {}",
                        path_error("read", &input.path, &err)
                    )));
                }
            };
            line_num += 1;
            if line_num <= input.offset {
                continue;
            }
            if i64::try_from(lines.len()).unwrap_or(i64::MAX) >= input.limit {
                break;
            }
            lines.push(format!("{line_num}\t{}", String::from_utf8_lossy(&line)));
        }

        if lines.is_empty() {
            return Ok(ToolResult::ok("(empty file or offset beyond end)"));
        }
        Ok(ToolResult::ok(lines.join("\n")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn run(input: serde_json::Value) -> ToolResult {
        FileReadTool
            .execute(&CancellationToken::new(), input.to_string().as_bytes())
            .await
            .expect("execute")
    }

    #[test]
    fn name() {
        assert_eq!(FileReadTool.name(), "file_read");
    }

    #[tokio::test]
    async fn missing_path_is_error() {
        let res = run(serde_json::json!({})).await;
        assert!(res.is_error);
        assert!(res.content.contains("path is required"));
    }

    #[tokio::test]
    async fn file_not_found_is_error() {
        let res = run(serde_json::json!({"path": "/nonexistent/file.txt"})).await;
        assert!(res.is_error);
        assert_eq!(
            res.content,
            "cannot open file: open /nonexistent/file.txt: no such file or directory"
        );
    }

    #[tokio::test]
    async fn invalid_json_is_hard_error() {
        let err = FileReadTool
            .execute(&CancellationToken::new(), b"{bad")
            .await;
        assert!(err.is_err());
    }

    #[tokio::test]
    async fn read_cases() {
        struct Case {
            name: &'static str,
            content: &'static str,
            offset: Option<i64>,
            limit: Option<i64>,
            want: &'static str,
        }
        let cases = [
            Case {
                name: "line numbers",
                content: "line one\nline two\nline three",
                offset: None,
                limit: None,
                want: "1\tline one\n2\tline two\n3\tline three",
            },
            Case {
                name: "offset skips lines",
                content: "line1\nline2\nline3",
                offset: Some(1),
                limit: None,
                want: "2\tline2\n3\tline3",
            },
            Case {
                name: "limit caps output",
                content: "l1\nl2\nl3\nl4\nl5\n",
                offset: None,
                limit: Some(3),
                want: "1\tl1\n2\tl2\n3\tl3",
            },
            Case {
                name: "empty file",
                content: "",
                offset: None,
                limit: None,
                want: "(empty file or offset beyond end)",
            },
            Case {
                name: "offset beyond end",
                content: "only one line",
                offset: Some(100),
                limit: None,
                want: "(empty file or offset beyond end)",
            },
            Case {
                name: "crlf stripped",
                content: "a\r\nb\r\n",
                offset: None,
                limit: None,
                want: "1\ta\n2\tb",
            },
            Case {
                name: "negative limit yields nothing",
                content: "a\nb\n",
                offset: None,
                limit: Some(-1),
                want: "(empty file or offset beyond end)",
            },
        ];
        let dir = tempfile::tempdir().expect("tempdir");
        for case in cases {
            let path = dir.path().join("file.txt");
            std::fs::write(&path, case.content).expect("write");
            let mut input = serde_json::json!({"path": path});
            if let Some(offset) = case.offset {
                input["offset"] = offset.into();
            }
            if let Some(limit) = case.limit {
                input["limit"] = limit.into();
            }
            let res = run(input).await;
            assert!(!res.is_error, "{}", case.name);
            assert_eq!(res.content, case.want, "{}", case.name);
        }
    }

    #[tokio::test]
    async fn overlong_line_is_read_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("long.txt");
        std::fs::write(&path, "a".repeat(MAX_LINE)).expect("write");
        let res = run(serde_json::json!({"path": path})).await;
        assert!(res.is_error);
        assert_eq!(res.content, "read error: bufio.Scanner: token too long");
    }
}
