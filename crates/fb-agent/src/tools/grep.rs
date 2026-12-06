use async_trait::async_trait;
use serde::Deserialize;
use tokio::process::Command;

use super::bash::{Captured, run_captured};
use super::{CancellationToken, Tool, ToolError, ToolResult, parse_input};

#[derive(Debug, Default, Clone, Copy)]
pub struct GrepTool;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Input {
    pattern: String,
    path: String,
    glob: String,
    r#type: String,
}

#[async_trait]
impl Tool for GrepTool {
    fn name(&self) -> &str {
        "grep"
    }

    async fn execute(
        &self,
        ctx: &CancellationToken,
        input: &[u8],
    ) -> Result<ToolResult, ToolError> {
        let input: Input = parse_input(input)?;
        if input.pattern.is_empty() {
            return Ok(ToolResult::error("pattern is required"));
        }

        let mut cmd = Command::new("rg");
        cmd.args(["--color=never", "-n", "--max-count=100"]);
        if !input.glob.is_empty() {
            cmd.args(["--glob", &input.glob]);
        }
        if !input.r#type.is_empty() {
            cmd.args(["--type", &input.r#type]);
        }
        cmd.arg(&input.pattern);
        cmd.arg(if input.path.is_empty() {
            "."
        } else {
            &input.path
        });

        let out = run_captured(cmd, ctx).await;
        if !out.success {
            if out.code == 1 && out.problems.is_empty() {
                return Ok(ToolResult::ok("no matches found"));
            }
            return Ok(ToolResult::error(format!("grep error: {}", failure(&out))));
        }
        Ok(ToolResult::ok(String::from_utf8_lossy(&out.stdout)))
    }
}

fn failure(out: &Captured) -> String {
    let mut reasons = Vec::new();
    if out.killed {
        reasons.push("cancelled, rg was killed".to_owned());
    }
    reasons.extend(out.problems.iter().cloned());
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !stderr.trim().is_empty() {
        reasons.push(stderr.into_owned());
    }
    if reasons.is_empty() {
        return format!("rg exited with code {} and printed nothing", out.code);
    }
    reasons.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn run(input: serde_json::Value) -> ToolResult {
        GrepTool
            .execute(&CancellationToken::new(), input.to_string().as_bytes())
            .await
            .expect("execute")
    }

    fn rg_available() -> bool {
        std::process::Command::new("rg")
            .arg("--version")
            .output()
            .is_ok()
    }

    #[test]
    fn name() {
        assert_eq!(GrepTool.name(), "grep");
    }

    #[tokio::test]
    async fn empty_pattern_is_error() {
        let res = run(serde_json::json!({"pattern": ""})).await;
        assert!(res.is_error);
        assert_eq!(res.content, "pattern is required");
    }

    #[tokio::test]
    async fn invalid_json_is_hard_error() {
        let res = GrepTool.execute(&CancellationToken::new(), b"{bad").await;
        assert!(res.is_err());
    }

    #[rstest::rstest]
    #[case::not_started(
        -1,
        false,
        &["rg could not start: No such file or directory (os error 2)"],
        "",
        "rg could not start: No such file or directory (os error 2)"
    )]
    #[case::cancelled(-1, true, &[], "", "cancelled, rg was killed")]
    #[case::stderr(2, false, &[], "regex parse error\n", "regex parse error\n")]
    #[case::silent(2, false, &[], "", "rg exited with code 2 and printed nothing")]
    fn a_failed_search_says_why(
        #[case] code: i32,
        #[case] killed: bool,
        #[case] problems: &[&str],
        #[case] stderr: &str,
        #[case] expected: &str,
    ) {
        let out = Captured {
            stdout: Vec::new(),
            stderr: stderr.as_bytes().to_vec(),
            code,
            success: false,
            killed,
            problems: problems.iter().map(|p| (*p).to_owned()).collect(),
        };
        assert_eq!(failure(&out), expected);
    }

    #[tokio::test]
    async fn search_cases() {
        if !rg_available() {
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.txt"), "alpha\nbeta\n").expect("seed");
        std::fs::write(dir.path().join("b.md"), "beta\n").expect("seed");

        let res = run(serde_json::json!({"pattern": "alp", "path": dir.path()})).await;
        assert!(!res.is_error);
        assert!(res.content.contains("1:alpha"));

        let res =
            run(serde_json::json!({"pattern": "beta", "path": dir.path(), "glob": "*.md"})).await;
        assert!(!res.is_error);
        assert!(res.content.contains("b.md"));
        assert!(!res.content.contains("a.txt"));

        let res = run(serde_json::json!({"pattern": "zzz", "path": dir.path()})).await;
        assert!(!res.is_error);
        assert_eq!(res.content, "no matches found");

        let res = run(serde_json::json!({"pattern": "(", "path": dir.path()})).await;
        assert!(res.is_error);
        assert!(res.content.starts_with("grep error: "));
    }
}
