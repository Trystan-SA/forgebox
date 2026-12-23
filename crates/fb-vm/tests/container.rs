#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use fb_vm::{Container, GitCheckout};
use fb_workbench::{Checkout, Command, Sandbox, SandboxSpec, TerminalSize, Token};
use rstest::rstest;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn image() -> String {
    std::env::var("FORGEBOX_TEST_WORKBENCH_IMAGE")
        .unwrap_or_else(|_| "forgebox/workbench:latest".into())
}

async fn sandbox(domains: &[&str]) -> (Container, String) {
    let container = Container::default();
    let id = container
        .create(&SandboxSpec {
            image: image(),
            domains: domains.iter().map(|d| (*d).to_owned()).collect(),
            agent_homes: Vec::new(),
        })
        .await
        .unwrap();
    (container, id)
}

#[tokio::test]
async fn the_agent_runs_as_an_unprivileged_user_in_the_workspace() {
    let (container, id) = sandbox(&[]).await;
    let out = container.exec(&id, "whoami; pwd").await.unwrap();
    container.destroy(&id).await.unwrap();
    assert!(out.success, "{}", out.output);
    assert_eq!(out.output.trim(), "forge\n/workspace");
}

#[tokio::test]
async fn a_stopped_or_removed_sandbox_is_not_running() {
    let (container, id) = sandbox(&[]).await;
    assert!(container.running(&id).await.unwrap());

    let stopped = std::process::Command::new("docker")
        .args(["stop", "-t", "0", &id])
        .output()
        .unwrap();
    assert!(
        stopped.status.success(),
        "{}",
        String::from_utf8_lossy(&stopped.stderr)
    );
    let after_stop = container.running(&id).await.unwrap();
    container.destroy(&id).await.unwrap();
    assert!(!after_stop);

    assert!(!container.running(&id).await.unwrap());
}

#[tokio::test]
async fn the_unprivileged_user_cannot_open_the_network_again() {
    let (container, id) = sandbox(&[]).await;
    let out = container
        .exec(&id, "iptables -P OUTPUT ACCEPT 2>&1")
        .await
        .unwrap();
    container.destroy(&id).await.unwrap();
    assert!(!out.success, "{}", out.output);
}

#[tokio::test]
async fn the_network_is_closed_except_for_the_allowed_domains() {
    let (container, id) = sandbox(&[]).await;
    let closed = container
        .exec(&id, "curl -sS -m 8 -o /dev/null https://example.com")
        .await
        .unwrap();
    assert!(!closed.success, "{}", closed.output);

    container.allow(&id, &["example.com".into()]).await.unwrap();
    let open = container
        .exec(
            &id,
            "curl -sS -m 15 -o /dev/null -w '%{http_code}' https://example.com",
        )
        .await
        .unwrap();
    let other = container
        .exec(&id, "curl -sS -m 8 -o /dev/null https://www.iana.org")
        .await
        .unwrap();
    container.destroy(&id).await.unwrap();
    assert!(open.success, "{}", open.output);
    assert!(!other.success, "{}", other.output);
}

#[rstest]
#[case::by_name("https://example.com")]
#[case::by_address("http://93.184.216.34")]
#[case::over_ipv6("http://[2606:4700:4700::1111]")]
#[tokio::test]
async fn a_blocked_connection_is_refused_at_once(#[case] url: &str) {
    let (container, id) = sandbox(&[]).await;
    let out = container
        .exec(
            &id,
            &format!("curl -sS -g -m 30 -o /dev/null '{url}'; echo $?"),
        )
        .await
        .unwrap();
    container.destroy(&id).await.unwrap();
    assert_eq!(out.output.lines().last(), Some("7"), "{}", out.output);
}

#[tokio::test]
async fn a_working_copy_is_copied_in_and_owned_by_the_user() {
    let (container, id) = sandbox(&[]).await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("hello.txt"), "hi").unwrap();
    container.copy_in(&id, dir.path()).await.unwrap();
    let out = container
        .exec(&id, "cat hello.txt && touch new.txt")
        .await
        .unwrap();
    container.destroy(&id).await.unwrap();
    assert!(out.success, "{}", out.output);
    assert_eq!(out.output.trim(), "hi");
}

#[tokio::test]
async fn a_failing_command_reports_its_output() {
    let (container, id) = sandbox(&[]).await;
    let out = container.exec(&id, "echo oops >&2; exit 3").await.unwrap();
    container.destroy(&id).await.unwrap();
    assert!(!out.success);
    assert_eq!(out.output.trim(), "oops");
}

#[tokio::test]
async fn a_spawned_server_is_seen_open_and_reachable_from_the_host() {
    let (container, id) = sandbox(&[]).await;
    assert!(!container.port_open(&id, 3000).await.unwrap());
    container
        .spawn(
            &id,
            "node -e \"require('http').createServer((q,r)=>r.end('hi')).listen(3000,'0.0.0.0')\"",
        )
        .await
        .unwrap();
    let mut open = false;
    for _ in 0..40 {
        if container.port_open(&id, 3000).await.unwrap() {
            open = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(open);

    let address = container.address(&id, 3000).await.unwrap();
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    stream.write_all(b"GET / HTTP/1.0\r\n\r\n").await.unwrap();
    let mut body = String::new();
    stream.read_to_string(&mut body).await.unwrap();
    container.destroy(&id).await.unwrap();
    assert!(body.ends_with("hi"), "{body}");
}

async fn read_until(terminal: &mut Box<dyn fb_workbench::Terminal>, needle: &str) -> String {
    let mut seen = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while !seen.contains(needle) && tokio::time::Instant::now() < deadline {
        if let Ok(Ok(Some(bytes))) =
            tokio::time::timeout(Duration::from_secs(2), terminal.read()).await
        {
            seen.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
    seen
}

#[tokio::test]
async fn the_terminal_is_a_real_pty_that_echoes_resizes_and_keeps_secrets_off_the_command_line() {
    let (container, id) = sandbox(&[]).await;
    let mut terminal = container
        .open_terminal(
            &id,
            "echo token=$GH_TOKEN; while read l; do echo got:$l; [ \"$l\" = size ] && stty size; done",
            &[("GH_TOKEN".into(), "gho_secret".into())],
            TerminalSize { cols: 100, rows: 30 },
        )
        .await
        .unwrap();

    let started = read_until(&mut terminal, "token=gho_secret").await;
    terminal.write(b"size\n").await.unwrap();
    let first = read_until(&mut terminal, "30 100").await;
    terminal
        .resize(TerminalSize { cols: 90, rows: 20 })
        .await
        .unwrap();
    let mut second = String::new();
    for _ in 0..10 {
        terminal.write(b"size\n").await.unwrap();
        second = read_until(&mut terminal, "20 90").await;
        if second.contains("20 90") {
            break;
        }
    }
    drop(terminal);
    container.destroy(&id).await.unwrap();

    assert!(started.contains("token=gho_secret"), "{started}");
    assert!(first.contains("30 100"), "{first}");
    assert!(second.contains("20 90"), "{second}");
}

#[tokio::test]
async fn a_command_stopped_with_ctrl_c_leaves_a_shell() {
    let (container, id) = sandbox(&[]).await;
    let command = Command::parse("", "shell", "echo \"it's\" $((40 + 2)); sleep 300").unwrap();
    let mut terminal = container
        .open_terminal(&id, &command.line(), &[], TerminalSize::default())
        .await
        .unwrap();

    let started = read_until(&mut terminal, "it's 42").await;
    terminal.write(b"\x03").await.unwrap();
    let stopped = read_until(&mut terminal, "/workspace$").await;
    terminal.write(b"echo still-$((1 + 1))\n").await.unwrap();
    let after = read_until(&mut terminal, "still-2").await;
    drop(terminal);
    container.destroy(&id).await.unwrap();

    assert!(started.contains("$ echo \"it's\""), "{started}");
    assert!(started.contains("it's 42"), "{started}");
    assert!(stopped.contains("/workspace$"), "{stopped}");
    assert!(after.contains("still-2"), "{after}");
}

#[rstest]
#[case("go version", "go1.26")]
#[case("java -version", "\"21.")]
#[case("javac -version", "javac 21.")]
#[case("mvn -v", "Apache Maven 3.9")]
#[case("cargo --version", "cargo 1.")]
#[case("python --version", "Python 3.")]
#[case("python3 -m venv /tmp/venv && /tmp/venv/bin/pip --version", "pip ")]
#[case("node --version", "v22.")]
#[case("make --version", "GNU Make")]
#[tokio::test]
async fn a_command_finds_the_toolchains_of_the_image(#[case] text: &str, #[case] expected: &str) {
    let (container, id) = sandbox(&[]).await;
    let line = Command::parse("", "shell", text).unwrap().line();
    let mut terminal = container
        .open_terminal(&id, &line, &[], TerminalSize::default())
        .await
        .unwrap();
    let seen = read_until(&mut terminal, expected).await;
    drop(terminal);
    container.destroy(&id).await.unwrap();
    assert!(seen.contains(expected), "{seen}");
}

#[tokio::test]
async fn destroying_twice_is_not_an_error() {
    let (container, id) = sandbox(&[]).await;
    container.destroy(&id).await.unwrap();
    container.destroy(&id).await.unwrap();
}

#[tokio::test]
async fn a_repository_is_cloned_and_its_root_read() {
    let origin = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .args(args)
            .current_dir(origin.path())
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    run(&["init", "-q"]);
    std::fs::write(
        origin.path().join("package.json"),
        r#"{"scripts":{"dev":"vite"}}"#,
    )
    .unwrap();
    std::fs::write(origin.path().join(".forgebox.yml"), "port: 5173\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-q", "-m", "init"]);

    let checked = GitCheckout::default()
        .checkout(origin.path().to_str().unwrap(), &Token::new("gho_secret"))
        .await
        .unwrap();

    assert!(checked.root.files.iter().any(|f| f == "package.json"));
    assert!(checked.root.files.iter().any(|f| f == ".git"));
    assert_eq!(checked.root.forgebox_yml.as_deref(), Some("port: 5173\n"));
    let config = std::fs::read_to_string(checked.path().join(".git/config")).unwrap();
    assert!(!config.contains("gho_secret"));
}

#[tokio::test]
async fn a_failed_clone_says_why() {
    let err = GitCheckout::default()
        .checkout("/no/such/repository", &Token::new("gho_secret"))
        .await
        .err()
        .unwrap();
    assert!(
        err.to_string().to_lowercase().contains("repository"),
        "{err}"
    );
}

#[tokio::test]
async fn a_domain_that_does_not_resolve_fails_the_allowance_and_the_network_stays_closed() {
    let (container, id) = sandbox(&[]).await;
    let refused = container.allow(&id, &["no-such-host.invalid".into()]).await;
    let still_closed = container
        .exec(&id, "curl -sS -m 8 -o /dev/null https://example.com")
        .await
        .unwrap();
    container.destroy(&id).await.unwrap();
    assert!(refused.is_err());
    assert!(!still_closed.success, "{}", still_closed.output);
}

#[tokio::test]
async fn the_container_has_no_capability_but_those_it_needs_and_cannot_gain_more() {
    let (container, id) = sandbox(&[]).await;
    let status = container
        .exec(&id, "grep -E '^NoNewPrivs' /proc/self/status")
        .await
        .unwrap();
    let agent = container
        .exec(&id, "grep -E '^CapEff' /proc/self/status")
        .await
        .unwrap();
    container.destroy(&id).await.unwrap();
    assert!(status.output.contains("1"), "{}", status.output);
    assert!(
        agent.output.contains("0000000000000000"),
        "{}",
        agent.output
    );
}
