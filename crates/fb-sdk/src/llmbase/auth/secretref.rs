use crate::error::{Error, Result};

/// Resolves a credential reference to its value.
///
/// - literal (`sk-...`): returned unchanged.
/// - `env://NAME`: the environment variable; an error if empty or unset.
/// - `file:///abs/path`: file contents, whitespace-trimmed.
/// - `exec://command args...`: stdout of the command (split on whitespace,
///   no shell), whitespace-trimmed. Dropping the future kills the process.
///
/// An empty reference is an error.
pub async fn resolve_secret(reference: &str) -> Result<String> {
    if reference.is_empty() {
        return Err(Error::Credential("empty secret reference".into()));
    }
    if let Some(name) = reference.strip_prefix("env://") {
        return match std::env::var_os(name) {
            Some(v) if !v.is_empty() => Ok(v.to_string_lossy().into_owned()),
            _ => Err(Error::Credential(format!(
                "env var {name:?} is empty or unset"
            ))),
        };
    }
    if let Some(path) = reference.strip_prefix("file://") {
        let bytes = tokio::fs::read(path)
            .await
            .map_err(|e| Error::Credential(format!("read secret file {path:?}: {e}")))?;
        return Ok(String::from_utf8_lossy(&bytes).trim().to_owned());
    }
    if let Some(cmd_line) = reference.strip_prefix("exec://") {
        let mut parts = cmd_line.split_whitespace();
        let Some(program) = parts.next() else {
            return Err(Error::Credential("empty exec secret command".into()));
        };
        let out = tokio::process::Command::new(program)
            .args(parts)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::inherit())
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|e| Error::Credential(format!("exec secret {cmd_line:?}: {e}")))?;
        if !out.status.success() {
            return Err(Error::Credential(format!(
                "exec secret {cmd_line:?}: {}",
                out.status
            )));
        }
        return Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned());
    }
    Ok(reference.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn resolve() {
        let dir = std::env::temp_dir().join(format!("fb-sdk-secret-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let token_file = dir.join("tok");
        std::fs::write(&token_file, "file-secret\n").unwrap();
        // PATH is always set; use it as a stable env fixture instead of mutating the environment.
        let path_value = std::env::var("PATH").unwrap();

        let file_ref = format!("file://{}", token_file.display());
        let cases: Vec<(&str, String, Option<String>)> = vec![
            (
                "literal",
                "sk-ant-api-abc".into(),
                Some("sk-ant-api-abc".into()),
            ),
            ("env", "env://PATH".into(), Some(path_value)),
            ("env missing", "env://NOPE_NOT_SET".into(), None),
            ("file trims", file_ref, Some("file-secret".into())),
            ("file missing", "file:///does/not/exist".into(), None),
            ("exec", "exec://printf hello".into(), Some("hello".into())),
            ("exec failure", "exec://false".into(), None),
            ("exec empty command", "exec://   ".into(), None),
            ("empty literal", String::new(), None),
        ];
        for (name, reference, want) in cases {
            let got = resolve_secret(&reference).await.ok();
            assert_eq!(got, want, "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
