use std::path::Path;
use std::process::Stdio;

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use fb_workbench::{APP_FOLDERS, App, Checked, Checkout, Error, Root, Token};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const GITHUB: &str = "https://github.com/";
const REFUSED_TOKEN: &str = "GitHub refused the token of the connection (revoked or expired): forget the connection and connect again";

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
        "--progress".into(),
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

fn explain_failure(repository: &str, stderr: &str) -> String {
    let refused = repository.starts_with(GITHUB)
        && (stderr.contains("could not read Username") || stderr.contains("Authentication failed"));
    if refused {
        format!("{REFUSED_TOKEN}. git said: {stderr}")
    } else {
        stderr.to_owned()
    }
}

#[must_use]
pub fn progress_lines(stderr: &str) -> String {
    stderr
        .lines()
        .map(|line| line.rsplit('\r').next().unwrap_or(line).trim_end())
        .filter(|line| !line.is_empty() && !line.starts_with("Cloning into"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn on_path(action: &'static str, path: &Path) -> impl FnOnce(std::io::Error) -> Error {
    move |err| Error::Backend(format!("{action} {}: {err}", path.display()))
}

async fn read_optional(path: &Path) -> Result<Option<String>, Error> {
    match tokio::fs::read_to_string(path).await {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(on_path("read", path)(err)),
    }
}

fn decoded(changes: &str) -> Result<Vec<u8>, Error> {
    STANDARD
        .decode(changes.split_whitespace().collect::<String>())
        .map_err(|err| Error::Backend(format!("reading the changes failed: {err}")))
}

async fn names(dir: &Path) -> Result<Vec<String>, Error> {
    let mut files = Vec::new();
    let mut entries = tokio::fs::read_dir(dir)
        .await
        .map_err(on_path("list", dir))?;
    while let Some(entry) = entries.next_entry().await.map_err(on_path("list", dir))? {
        files.push(entry.file_name().to_string_lossy().into_owned());
    }
    Ok(files)
}

pub async fn read_root(dir: &Path) -> Result<Root, Error> {
    let files = names(dir).await?;
    let mut apps = Vec::new();
    for folder in APP_FOLDERS {
        let inside = dir.join(folder);
        let Some(package_json) = read_optional(&inside.join("package.json")).await? else {
            continue;
        };
        apps.push(App {
            folder: folder.to_owned(),
            files: names(&inside).await?,
            package_json: Some(package_json),
        });
    }
    Ok(Root {
        files,
        package_json: read_optional(&dir.join("package.json")).await?,
        forgebox_yml: read_optional(&dir.join(".forgebox.yml")).await?,
        apps,
    })
}

impl GitCheckout {
    pub async fn push(
        &self,
        repository: &str,
        token: &Token,
        branch: &str,
        title: &str,
        changes: &str,
    ) -> Result<String, Error> {
        let patch = decoded(changes)?;
        let checked = self.checkout(repository, token).await?;
        let dir = checked.path();
        let base = self
            .run(dir, &["symbolic-ref", "--short", "HEAD"], &[], None)
            .await?;
        self.run(dir, &["checkout", "-q", "-b", branch], &[], None)
            .await?;
        self.run(
            dir,
            &["apply", "--index", "--whitespace=nowarn"],
            &[],
            Some(&patch),
        )
        .await?;
        self.run(
            dir,
            &[
                "-c",
                "user.name=ForgeBox",
                "-c",
                "user.email=forgebox@localhost",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-q",
                "--no-verify",
                "-m",
                title,
            ],
            &[],
            None,
        )
        .await?;
        let target = format!("HEAD:refs/heads/{branch}");
        self.run(
            dir,
            &["push", "-q", "--no-verify", "origin", &target],
            &auth_environment(repository, token),
            None,
        )
        .await?;
        Ok(base)
    }

    async fn run(
        &self,
        dir: &Path,
        args: &[&str],
        env: &[(String, String)],
        input: Option<&[u8]>,
    ) -> Result<String, Error> {
        let what = args
            .iter()
            .find(|a| {
                matches!(
                    **a,
                    "symbolic-ref" | "checkout" | "apply" | "commit" | "push"
                )
            })
            .copied()
            .unwrap_or("command");
        let failed = |err: std::io::Error| Error::Backend(format!("git {what} failed: {err}"));
        let mut child = Command::new(&self.git)
            .arg("-C")
            .arg(dir)
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(args)
            .envs(env.iter().cloned())
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(failed)?;
        if let (Some(bytes), Some(mut stdin)) = (input, child.stdin.take()) {
            stdin.write_all(bytes).await.map_err(failed)?;
        }
        let out = child.wait_with_output().await.map_err(failed)?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(Error::Backend(format!(
                "git {what} failed: {}",
                stderr.trim()
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }
}

#[async_trait]
impl Checkout for GitCheckout {
    async fn apply(&self, checked: Checked, changes: &str) -> Result<Checked, Error> {
        let patch = decoded(changes)?;
        self.run(
            checked.path(),
            &["apply", "--whitespace=nowarn"],
            &[],
            Some(&patch),
        )
        .await?;
        let root = read_root(checked.path()).await?;
        let mut checked = checked;
        checked.root = root;
        Ok(checked)
    }

    async fn checkout(&self, repository: &str, token: &Token) -> Result<Checked, Error> {
        let dir = tempfile::tempdir().map_err(|err| {
            Error::Backend(format!("create a temporary directory for the clone: {err}"))
        })?;
        let out = Command::new(&self.git)
            .args(clone_args(repository, dir.path()))
            .envs(auth_environment(repository, token))
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|err| Error::Backend(format!("{} clone did not start: {err}", self.git)))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stderr = stderr.trim();
            let stderr = if stderr.is_empty() {
                "(no output)"
            } else {
                stderr
            };
            return Err(Error::Backend(format!(
                "{} clone failed ({}): {}",
                self.git,
                out.status,
                explain_failure(repository, stderr)
            )));
        }
        let root = read_root(dir.path()).await?;
        let mut checked = Checked::new(dir, root);
        checked.log = progress_lines(&String::from_utf8_lossy(&out.stderr));
        Ok(checked)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn the_address_comes_after_a_double_dash_so_it_cannot_be_an_option() {
        let args = clone_args("--upload-pack=evil", &PathBuf::from("/tmp/x"));
        assert_eq!(
            args,
            ["clone", "--progress", "--", "--upload-pack=evil", "/tmp/x"]
        );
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

    #[rstest::rstest]
    #[case::git_2_39(
        "https://github.com/acme/shop.git",
        "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
        true
    )]
    #[case::git_2_47(
        "https://github.com/acme/shop.git",
        "fatal: Authentication failed for 'https://github.com/acme/shop.git/'",
        true
    )]
    #[case::not_found(
        "https://github.com/acme/shop.git",
        "fatal: repository not found",
        false
    )]
    #[case::another_host(
        "https://gitlab.example.com/acme/shop.git",
        "fatal: could not read Username for 'https://gitlab.example.com'",
        false
    )]
    fn a_token_that_github_refuses_is_named_as_the_cause(
        #[case] repository: &str,
        #[case] stderr: &str,
        #[case] named: bool,
    ) {
        let explained = explain_failure(repository, stderr);
        assert_eq!(explained.contains(REFUSED_TOKEN), named, "{explained}");
        assert!(explained.contains(stderr), "{explained}");
    }

    #[rstest::rstest]
    #[case::overwritten_percentages(
        "Cloning into '/tmp/.tmpX'...\nReceiving objects:  10%\rReceiving objects: 100%\rReceiving objects: 100% (5/5), done.\n",
        "Receiving objects: 100% (5/5), done."
    )]
    #[case::several_lines(
        "remote: Counting objects: 5\nremote: Total 5\n",
        "remote: Counting objects: 5\nremote: Total 5"
    )]
    #[case::nothing("Cloning into 'x'...\n", "")]
    fn git_progress_keeps_what_is_readable(#[case] stderr: &str, #[case] expected: &str) {
        assert_eq!(progress_lines(stderr), expected);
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

    fn fake_git(dir: &std::path::Path) -> String {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.join("git");
        std::fs::write(
            &script,
            "#!/bin/sh\n[ \"$1\" = probe ] && exit 0\necho 'fatal: repository not found' >&2\nexit 128\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        crate::executable(&script);
        script.to_str().unwrap().to_owned()
    }

    #[rstest::rstest]
    #[case::exits_non_zero(true, &["clone failed (exit status: 128): fatal: repository not found"])]
    #[case::does_not_start(
        false,
        &["/nonexistent/fb-git clone did not start", "No such file or directory"]
    )]
    #[tokio::test]
    async fn a_failed_clone_names_the_command_its_status_and_its_output(
        #[case] runs: bool,
        #[case] expected: &[&str],
    ) {
        let dir = tempfile::tempdir().unwrap();
        let git = if runs {
            fake_git(dir.path())
        } else {
            "/nonexistent/fb-git".to_owned()
        };
        let err = GitCheckout { git }
            .checkout("https://example.com/acme/shop.git", &Token::new("tok"))
            .await
            .err()
            .unwrap()
            .to_string();
        for fragment in expected {
            assert!(err.contains(fragment), "{fragment:?} in {err:?}");
        }
    }

    #[tokio::test]
    async fn a_root_that_cannot_be_listed_names_its_path() {
        let err = read_root(&PathBuf::from("/nonexistent/fb-root"))
            .await
            .err()
            .unwrap()
            .to_string();
        assert!(err.starts_with("list /nonexistent/fb-root: "), "{err}");
        assert!(err.contains("No such file or directory"), "{err}");
    }

    fn git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@localhost"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn remote() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q", "-b", "trunk"]);
        std::fs::write(dir.path().join("a.txt"), "old\n").unwrap();
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-q", "-m", "start"]);
        let address = dir.path().display().to_string();
        (dir, address)
    }

    const PATCH: &str =
        "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-old\n+new\n";

    #[tokio::test]
    async fn applied_changes_are_in_the_checkout_and_its_root_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q"]);
        let added = "diff --git a/package.json b/package.json\nnew file mode 100644\n\
                     --- /dev/null\n+++ b/package.json\n@@ -0,0 +1 @@\n+{}\n";
        let root = read_root(dir.path()).await.unwrap();

        let checked = GitCheckout::default()
            .apply(Checked::new(dir, root), &STANDARD.encode(added))
            .await
            .unwrap();

        assert_eq!(checked.root.package_json.as_deref(), Some("{}\n"));
    }

    #[tokio::test]
    async fn the_changes_are_pushed_on_a_new_branch_and_the_default_one_is_named() {
        let (dir, address) = remote();

        let base = GitCheckout::default()
            .push(
                &address,
                &Token::new("tok"),
                "forgebox/x",
                "New text",
                &STANDARD.encode(PATCH),
            )
            .await
            .unwrap();

        assert_eq!(base, "trunk");
        assert_eq!(git(dir.path(), &["show", "forgebox/x:a.txt"]), "new");
        assert_eq!(git(dir.path(), &["show", "trunk:a.txt"]), "old");
        assert_eq!(
            git(dir.path(), &["log", "-1", "--format=%s|%an", "forgebox/x"]),
            "New text|ForgeBox"
        );
    }

    #[tokio::test]
    async fn changes_that_do_not_apply_push_nothing_and_say_why() {
        let (dir, address) = remote();
        let stale = PATCH.replace("-old", "-gone");

        let err = GitCheckout::default()
            .push(
                &address,
                &Token::new("tok"),
                "forgebox/x",
                "T",
                &STANDARD.encode(stale),
            )
            .await
            .unwrap_err()
            .to_string();

        assert!(err.contains("git apply failed"), "{err}");
        assert_eq!(git(dir.path(), &["branch", "--list", "forgebox/x"]), "");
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
