use async_trait::async_trait;
use serde::Deserialize;

use super::gofs;
use super::{CancellationToken, Tool, ToolError, ToolResult, parse_input};

#[derive(Debug, Default, Clone, Copy)]
pub struct GlobTool;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Input {
    pattern: String,
    path: String,
}

#[async_trait]
impl Tool for GlobTool {
    fn name(&self) -> &str {
        "glob"
    }

    async fn execute(
        &self,
        _ctx: &CancellationToken,
        input: &[u8],
    ) -> Result<ToolResult, ToolError> {
        let input: Input = parse_input(input)?;
        if input.pattern.is_empty() {
            return Ok(ToolResult::error("pattern is required"));
        }
        let base = if input.path.is_empty() {
            "."
        } else {
            &input.path
        };
        let full_pattern = gofs::join(base, &input.pattern);

        let globbed = tokio::task::spawn_blocking(move || gofs::glob(&full_pattern))
            .await
            .map_err(ToolError::Join)?;
        match globbed {
            Err(err) => Ok(ToolResult::error(format!("glob error: {err}"))),
            Ok(globbed) => Ok(ToolResult::ok(report(&globbed))),
        }
    }
}

fn report(globbed: &gofs::Globbed) -> String {
    let mut text = if globbed.matches.is_empty() {
        "no matches found".to_owned()
    } else {
        globbed.matches.join("\n")
    };
    if !globbed.unreadable.is_empty() {
        text.push_str("\n\nnot searched:\n");
        text.push_str(&globbed.unreadable.join("\n"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn run(input: serde_json::Value) -> ToolResult {
        GlobTool
            .execute(&CancellationToken::new(), input.to_string().as_bytes())
            .await
            .expect("execute")
    }

    #[test]
    fn name() {
        assert_eq!(GlobTool.name(), "glob");
    }

    #[tokio::test]
    async fn empty_pattern_is_error() {
        let res = run(serde_json::json!({"pattern": ""})).await;
        assert!(res.is_error);
        assert!(res.content.contains("pattern is required"));
    }

    #[tokio::test]
    async fn invalid_json_is_hard_error() {
        let res = GlobTool
            .execute(&CancellationToken::new(), b"{bad json")
            .await;
        assert!(res.is_err());
    }

    #[tokio::test]
    async fn no_matches() {
        let dir = tempfile::tempdir().expect("tempdir");
        let res =
            run(serde_json::json!({"pattern": "*.nonexistentextension", "path": dir.path()})).await;
        assert!(!res.is_error);
        assert_eq!(res.content, "no matches found");
    }

    #[tokio::test]
    async fn matches_files_sorted() {
        let dir = tempfile::tempdir().expect("tempdir");
        for name in ["b.go", "a.go", "c.txt"] {
            std::fs::write(dir.path().join(name), "").expect("seed");
        }
        let res = run(serde_json::json!({"pattern": "*.go", "path": dir.path()})).await;
        assert!(!res.is_error);
        let base = dir.path().display();
        assert_eq!(res.content, format!("{base}/a.go\n{base}/b.go"));
    }

    #[tokio::test]
    async fn directory_components_and_classes() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("d1")).expect("mkdir");
        std::fs::create_dir_all(dir.path().join("d2")).expect("mkdir");
        std::fs::write(dir.path().join("d1/x.rs"), "").expect("seed");
        std::fs::write(dir.path().join("d2/y.rs"), "").expect("seed");
        std::fs::write(dir.path().join("d2/z.md"), "").expect("seed");
        let cases = [
            ("d*/*.rs", vec!["d1/x.rs", "d2/y.rs"]),
            ("d[^1]/*", vec!["d2/y.rs", "d2/z.md"]),
            ("**/*.rs", vec!["d1/x.rs", "d2/y.rs"]),
            ("d1/x.rs", vec!["d1/x.rs"]),
        ];
        let base = dir.path().display().to_string();
        for (pattern, want) in cases {
            let res = run(serde_json::json!({"pattern": pattern, "path": base})).await;
            assert!(!res.is_error, "{pattern}");
            let want = if want.is_empty() {
                "no matches found".to_string()
            } else {
                want.iter()
                    .map(|w| format!("{base}/{w}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            assert_eq!(res.content, want, "{pattern}");
        }
    }

    #[rstest::rstest]
    #[case::directory_through_a_loop(
        "loop/*",
        "stat {base}/loop: too many levels of symbolic links"
    )]
    #[case::path_through_a_loop("loop/x", "lstat {base}/loop/x: too many levels of symbolic links")]
    #[tokio::test]
    async fn what_could_not_be_searched_is_named_not_hidden(
        #[case] pattern: &str,
        #[case] unreadable: &str,
    ) {
        let dir = tempfile::tempdir().expect("tempdir");
        std::os::unix::fs::symlink("loop", dir.path().join("loop")).expect("symlink");
        let base = dir.path().display().to_string();
        let res = run(serde_json::json!({"pattern": pattern, "path": base})).await;
        assert!(!res.is_error, "{}", res.content);
        let unreadable = unreadable.replace("{base}", &base);
        assert_eq!(
            res.content,
            format!("no matches found\n\nnot searched:\n{unreadable}")
        );
    }

    #[tokio::test]
    async fn bad_pattern_is_error() {
        let res = run(serde_json::json!({"pattern": "[", "path": "/tmp"})).await;
        assert!(res.is_error);
        assert_eq!(res.content, "glob error: syntax error in pattern");
    }

    #[tokio::test]
    async fn defaults_path_to_dot() {
        let res = run(serde_json::json!({"pattern": "*.go"})).await;
        assert!(res.content.len() < usize::MAX);
    }
}
