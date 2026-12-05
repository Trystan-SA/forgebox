//! `file_write` tool: creates or overwrites a file, creating parent directories.

use async_trait::async_trait;
use serde::Deserialize;
use tokio::fs::{DirBuilder, OpenOptions};
use tokio::io::AsyncWriteExt;

use super::gofs::{dir, path_error, reason};
use super::{CancellationToken, Tool, ToolError, ToolResult, parse_input};

/// Creates or overwrites files.
#[derive(Debug, Default, Clone, Copy)]
pub struct FileWriteTool;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Input {
    path: String,
    content: String,
}

#[async_trait]
impl Tool for FileWriteTool {
    fn name(&self) -> &str {
        "file_write"
    }

    async fn execute(
        &self,
        _ctx: &CancellationToken,
        input: &[u8],
    ) -> Result<ToolResult, ToolError> {
        let input: Input = parse_input(input)?;
        if input.path.is_empty() {
            return Ok(ToolResult::error("path is required"));
        }

        let parent = dir(&input.path);
        if let Err(err) = DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(&parent)
            .await
        {
            return Ok(ToolResult::error(format!(
                "cannot create directory: mkdir {parent}: {}",
                reason(&err)
            )));
        }

        if let Err(err) = write_file(&input.path, input.content.as_bytes()).await {
            return Ok(ToolResult::error(format!(
                "write error: {}",
                path_error("open", &input.path, &err)
            )));
        }
        Ok(ToolResult::ok(format!(
            "wrote {} bytes to {}",
            input.content.len(),
            input.path
        )))
    }
}

/// `os.WriteFile(path, data, 0o644)`: create or truncate.
pub(crate) async fn write_file(path: &str, data: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(path)
        .await?;
    file.write_all(data).await?;
    file.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn run(input: serde_json::Value) -> ToolResult {
        FileWriteTool
            .execute(&CancellationToken::new(), input.to_string().as_bytes())
            .await
            .expect("execute")
    }

    #[test]
    fn name() {
        assert_eq!(FileWriteTool.name(), "file_write");
    }

    #[tokio::test]
    async fn missing_path_is_error() {
        let res = run(serde_json::json!({"content": "hello"})).await;
        assert!(res.is_error);
        assert!(res.content.contains("path is required"));
    }

    #[tokio::test]
    async fn invalid_json_is_hard_error() {
        let res = FileWriteTool
            .execute(&CancellationToken::new(), b"{bad")
            .await;
        assert!(res.is_err());
    }

    #[tokio::test]
    async fn write_cases() {
        let cases = [
            (
                "create file",
                "out.txt",
                None,
                "hello world",
                "wrote 11 bytes to",
            ),
            (
                "nested dirs",
                "nested/deep/file.txt",
                None,
                "data",
                "wrote 4 bytes to",
            ),
            (
                "overwrite",
                "file.txt",
                Some("original"),
                "replaced",
                "wrote 8 bytes to",
            ),
            ("empty content", "empty.txt", None, "", "wrote 0 bytes to"),
        ];
        for (name, rel, existing, content, want_prefix) in cases {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join(rel);
            if let Some(existing) = existing {
                std::fs::write(&path, existing).expect("seed");
            }
            let res = run(serde_json::json!({"path": path, "content": content})).await;
            assert!(!res.is_error, "{name}");
            assert_eq!(
                res.content,
                format!("{want_prefix} {}", path.display()),
                "{name}"
            );
            assert_eq!(
                std::fs::read_to_string(&path).expect("read"),
                content,
                "{name}"
            );
        }
    }

    #[tokio::test]
    async fn write_into_file_as_directory_is_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, "x").expect("seed");
        let res = run(serde_json::json!({"path": blocker.join("child.txt"), "content": "x"})).await;
        assert!(res.is_error);
        assert!(res.content.starts_with("cannot create directory: mkdir "));
    }
}
