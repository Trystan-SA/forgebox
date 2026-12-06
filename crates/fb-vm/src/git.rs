use std::path::Path;
use std::process::Stdio;

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use fb_workbench::{Checked, Checkout, Error, Root, Token};
use tokio::process::Command;

const GITHUB: &str = "https://github.com/";

#[derive(Debug, Clone)]
pub struct GitCheckout {
    pub git: String,
}

impl Default for GitCheckout {
    fn default() -> Self {
        Self { git: "git".into() }
    }
}

#[must_use]
pub fn clone_args(repository: &str, dir: &Path) -> Vec<String> {
    vec![
        "clone".into(),
        "--".into(),
        repository.into(),
        dir.display().to_string(),
    ]
}

#[must_use]
pub fn auth_environment(repository: &str, token: &Token) -> Vec<(String, String)> {
    let mut env = vec![("GIT_TERMINAL_PROMPT".to_owned(), "0".to_owned())];
    if repository.starts_with(GITHUB) {
        let credentials = STANDARD.encode(format!("x-access-token:{}", token.expose()));
        env.push(("GIT_CONFIG_COUNT".into(), "1".into()));
        env.push((
            "GIT_CONFIG_KEY_0".into(),
            format!("http.{GITHUB}.extraHeader"),
        ));
        env.push((
            "GIT_CONFIG_VALUE_0".into(),
            format!("Authorization: Basic {credentials}"),
        ));
    }
    env
}

fn backend(err: impl std::fmt::Display) -> Error {
    Error::Backend(err.to_string())
}

async fn read_optional(path: &Path) -> Result<Option<String>, Error> {
    match tokio::fs::read_to_string(path).await {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(backend(err)),
    }
}

pub async fn read_root(dir: &Path) -> Result<Root, Error> {
    let mut files = Vec::new();
    let mut entries = tokio::fs::read_dir(dir).await.map_err(backend)?;
    while let Some(entry) = entries.next_entry().await.map_err(backend)? {
        files.push(entry.file_name().to_string_lossy().into_owned());
    }
    Ok(Root {
        files,
        package_json: read_optional(&dir.join("package.json")).await?,
        forgebox_yml: read_optional(&dir.join(".forgebox.yml")).await?,
    })
}

#[async_trait]
impl Checkout for GitCheckout {
    async fn checkout(&self, repository: &str, token: &Token) -> Result<Checked, Error> {
        let dir = tempfile::tempdir().map_err(backend)?;
        let out = Command::new(&self.git)
            .args(clone_args(repository, dir.path()))
            .envs(auth_environment(repository, token))
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await
            .map_err(backend)?;
        if !out.status.success() {
            return Err(Error::Backend(
                String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            ));
        }
        let root = read_root(dir.path()).await?;
        Ok(Checked::new(dir, root))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn the_address_comes_after_a_double_dash_so_it_cannot_be_an_option() {
        let args = clone_args("--upload-pack=evil", &PathBuf::from("/tmp/x"));
        assert_eq!(args, ["clone", "--", "--upload-pack=evil", "/tmp/x"]);
    }

    #[test]
    fn the_token_goes_only_to_github_and_only_through_the_environment() {
        let env = auth_environment(
            "https://github.com/acme/shop.git",
            &Token::new("gho_secret"),
        );
        let get = |key: &str| env.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
        assert_eq!(get("GIT_CONFIG_COUNT").as_deref(), Some("1"));
        assert_eq!(
            get("GIT_CONFIG_KEY_0").as_deref(),
            Some("http.https://github.com/.extraHeader")
        );
        let value = get("GIT_CONFIG_VALUE_0").unwrap();
        assert!(value.starts_with("Authorization: Basic "));
        assert!(!value.contains("gho_secret"));
        assert_eq!(get("GIT_TERMINAL_PROMPT").as_deref(), Some("0"));
    }

    #[test]
    fn the_header_is_base64_of_the_token_as_a_password() {
        let env = auth_environment("https://github.com/a/b", &Token::new("tok"));
        let value = env
            .iter()
            .find(|(k, _)| k == "GIT_CONFIG_VALUE_0")
            .unwrap()
            .1
            .clone();
        assert_eq!(value, "Authorization: Basic eC1hY2Nlc3MtdG9rZW46dG9r");
    }

    #[test]
    fn no_other_host_gets_the_token() {
        for repository in [
            "https://gitlab.example.com/acme/shop.git",
            "https://github.com.evil.example/acme/shop.git",
            "ssh://git@github.com/acme/shop.git",
            "git@github.com:acme/shop.git",
        ] {
            let env = auth_environment(repository, &Token::new("gho_secret"));
            assert!(
                !env.iter().any(|(k, _)| k.starts_with("GIT_CONFIG")),
                "{repository}"
            );
            assert!(
                env.iter()
                    .any(|(k, v)| k == "GIT_TERMINAL_PROMPT" && v == "0")
            );
        }
    }

    #[tokio::test]
    async fn the_root_lists_names_and_reads_the_two_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("package.json"), r#"{"scripts":{}}"#).unwrap();
        std::fs::write(dir.path().join(".forgebox.yml"), "port: 3000\n").unwrap();
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::create_dir(dir.path().join(".git")).unwrap();

        let root = read_root(dir.path()).await.unwrap();

        let mut files = root.files.clone();
        files.sort();
        assert_eq!(files, [".forgebox.yml", ".git", "package.json", "src"]);
        assert_eq!(root.package_json.as_deref(), Some(r#"{"scripts":{}}"#));
        assert_eq!(root.forgebox_yml.as_deref(), Some("port: 3000\n"));
    }

    #[tokio::test]
    async fn a_root_without_those_files_has_none() {
        let dir = tempfile::tempdir().unwrap();
        let root = read_root(dir.path()).await.unwrap();
        assert!(root.files.is_empty());
        assert_eq!(root.package_json, None);
        assert_eq!(root.forgebox_yml, None);
    }
}
