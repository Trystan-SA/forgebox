use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use fb_workbench::{AgentHome, Error, Exec, Lines, Sandbox, SandboxSpec, Terminal, TerminalSize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Split};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::{Child, ChildStdout, Command};
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::pty::PtyTerminal;

pub const USER: &str = "forge";
pub const WORKDIR: &str = "/workspace";

#[derive(Debug, Clone)]
pub struct Container {
    pub docker: String,
    pub memory: String,
    pub cpus: String,
    tunnels: Arc<Mutex<HashMap<(String, u16), Tunnel>>>,
}

#[derive(Debug)]
struct Tunnel {
    address: SocketAddr,
    task: JoinHandle<()>,
}

impl Default for Container {
    fn default() -> Self {
        Self {
            docker: "docker".into(),
            memory: "4g".into(),
            cpus: "2".into(),
            tunnels: Arc::default(),
        }
    }
}

#[must_use]
pub fn tunnel_args(name: &str, port: u16) -> Vec<String> {
    let script = format!(
        "exec 3<>/dev/tcp/127.0.0.1/{port}; exec 4<&0; cat <&4 >&3 & cat <&3; kill $! 2>/dev/null"
    );
    strings(&["exec", "-i", "-u", USER, name, "bash", "-c", &script])
}

#[must_use]
pub fn valid_domain(domain: &str) -> bool {
    let label = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    domain.len() <= 253 && domain.split('.').all(label)
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

#[must_use]
pub fn run_args(name: &str, image: &str, limits: &Container, homes: &[AgentHome]) -> Vec<String> {
    let mut args = strings(&["run", "-d", "--init", "--name", name]);
    for home in homes {
        args.extend(strings(&["-v", &format!("{}:{}", home.volume, home.path)]));
    }
    args.extend(strings(&[
        "--cap-drop",
        "ALL",
        "--cap-add",
        "NET_ADMIN",
        "--cap-add",
        "CHOWN",
        "--cap-add",
        "DAC_OVERRIDE",
        "--cap-add",
        "FOWNER",
        "--cap-add",
        "SETUID",
        "--cap-add",
        "SETGID",
        "--security-opt",
        "no-new-privileges",
        "--label",
        "forgebox.workbench=1",
        "--memory",
        &limits.memory,
        "--cpus",
        &limits.cpus,
        "--pids-limit",
        "1024",
        image,
        "sleep",
        "infinity",
    ]));
    args
}

#[must_use]
pub fn exec_args(name: &str, user: &str, command: &str, detached: bool) -> Vec<String> {
    let mut args = strings(&["exec"]);
    let wrapped = if detached {
        args.push("-d".into());
        format!("exec >/tmp/run.log 2>&1; {command}")
    } else {
        format!("exec 2>&1; {command}")
    };
    args.extend(strings(&["-u", user, "-w", WORKDIR, name, "sh", "-lc"]));
    args.push(wrapped);
    args
}

#[must_use]
pub fn stream_args(name: &str, command: &str, env: &[String]) -> Vec<String> {
    let mut args = strings(&["exec", "-i", "-u", USER, "-w", WORKDIR]);
    for variable in env {
        args.extend(strings(&["-e", variable]));
    }
    args.extend(strings(&[name, "sh", "-lc", command]));
    args
}

#[must_use]
pub fn terminal_args(name: &str, command: &str, env: &[String]) -> Vec<String> {
    let mut args = strings(&["exec", "-it", "-u", USER, "-w", WORKDIR]);
    for variable in env {
        args.extend(strings(&["-e", variable]));
    }
    args.extend(strings(&[name, "sh", "-lc", command]));
    args
}

#[must_use]
pub fn network_base() -> String {
    [
        "set -e",
        "iptables -F OUTPUT",
        "iptables -P OUTPUT DROP",
        "iptables -A OUTPUT -o lo -j ACCEPT",
        "iptables -A OUTPUT -m state --state ESTABLISHED,RELATED -j ACCEPT",
        "for ns in $(awk '/^nameserver/ {print $2}' /etc/resolv.conf | grep -v ':' || true); do",
        "iptables -A OUTPUT -p udp -d \"$ns\" --dport 53 -j ACCEPT",
        "iptables -A OUTPUT -p tcp -d \"$ns\" --dport 53 -j ACCEPT",
        "done",
        "ip6tables -P OUTPUT DROP",
        "iptables -A OUTPUT -p tcp -j REJECT --reject-with tcp-reset",
        "iptables -A OUTPUT -j REJECT",
        "ip6tables -A OUTPUT -j REJECT",
        "iptables -S OUTPUT | grep -q -- '-P OUTPUT DROP'",
        "ip6tables -S OUTPUT | grep -q -- '-P OUTPUT DROP'",
    ]
    .join("\n")
}

pub fn network_allow(domains: &[String]) -> Result<String, Error> {
    if domains.is_empty() {
        return Ok(String::new());
    }
    let mut lines = vec!["set -e".to_owned()];
    for domain in domains {
        if !valid_domain(domain) {
            return Err(Error::Backend(format!("refused domain {domain:?}")));
        }
        lines.push(format!(
            "ips=$(getent ahostsv4 {domain} | awk '{{print $1}}' | sort -u)"
        ));
        lines.push(format!(
            "[ -n \"$ips\" ] || {{ echo 'cannot resolve {domain}' >&2; exit 1; }}"
        ));
        lines.push("for ip in $ips; do iptables -I OUTPUT -d \"$ip\" -j ACCEPT; done".to_owned());
    }
    Ok(lines.join("\n"))
}

struct Cleanup {
    docker: String,
    name: String,
    armed: bool,
}

impl Cleanup {
    fn new(docker: &str, name: &str) -> Self {
        Self {
            docker: docker.to_owned(),
            name: name.to_owned(),
            armed: true,
        }
    }

    fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let docker = self.docker.clone();
        let name = self.name.clone();
        let removal = std::thread::Builder::new()
            .name("fb-wb-cleanup".into())
            .spawn(move || remove_abandoned(&docker, &name));
        if let Err(err) = removal {
            tracing::warn!(container = %self.name, error = %err, "abandoned container not removed: no thread to remove it");
        }
    }
}

fn remove_abandoned(docker: &str, name: &str) {
    let removed = std::process::Command::new(docker)
        .args(["rm", "-f", name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output();
    match removed {
        Ok(out) if out.status.success() => {}
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            tracing::warn!(
                container = %name,
                status = %out.status,
                stderr = %stderr.trim(),
                "abandoned container not removed"
            );
        }
        Err(err) => {
            tracing::warn!(container = %name, program = %docker, error = %err, "abandoned container not removed: the program did not start");
        }
    }
}

fn subcommand(args: &[String]) -> &str {
    args.first().map_or("", String::as_str)
}

fn running_state(inspected: &str) -> Result<bool, Error> {
    match inspected.trim() {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(Error::Backend(format!(
            "docker container inspect gave a state that is neither true nor false: {other:?}"
        ))),
    }
}

fn failed(docker: &str, args: &[String], out: &std::process::Output) -> Error {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stderr = stderr.trim();
    let stderr = if stderr.is_empty() {
        "(no output)"
    } else {
        stderr
    };
    Error::Backend(format!(
        "{docker} {} failed ({}): {stderr}",
        subcommand(args),
        out.status
    ))
}

async fn tunnel(docker: String, name: String, port: u16, listener: TcpListener) {
    loop {
        match listener.accept().await {
            Ok((client, _)) => {
                tokio::spawn(carry(docker.clone(), name.clone(), port, client));
            }
            Err(err) => {
                tracing::warn!(container = %name, port, error = %err, "preview tunnel stopped accepting; the next request opens a new one");
                return;
            }
        }
    }
}

async fn carry(docker: String, name: String, port: u16, mut client: TcpStream) {
    let spawned = Command::new(&docker)
        .args(tunnel_args(&name, port))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(err) => {
            tracing::warn!(container = %name, port, program = %docker, error = %err, "preview connection dropped: the tunnel program did not start");
            return;
        }
    };
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        tracing::warn!(container = %name, port, "preview connection dropped: the tunnel process has no pipes");
        return;
    };
    let mut remote = tokio::io::join(stdout, stdin);
    if let Err(err) = tokio::io::copy_bidirectional(&mut client, &mut remote).await {
        tracing::debug!(container = %name, port, error = %err, "preview connection ended by a peer");
    }
}

impl Container {
    async fn docker(&self, args: &[String]) -> Result<std::process::Output, Error> {
        Command::new(&self.docker)
            .args(args)
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|err| {
                Error::Backend(format!(
                    "{} {} did not start: {err}",
                    self.docker,
                    subcommand(args)
                ))
            })
    }

    async fn docker_ok(&self, args: &[String]) -> Result<String, Error> {
        let out = self.docker(args).await?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned());
        }
        Err(failed(&self.docker, args, &out))
    }

    async fn as_root(&self, id: &str, script: &str) -> Result<(), Error> {
        if script.is_empty() {
            return Ok(());
        }
        let args = strings(&["exec", "-u", "root", id, "sh", "-c", script]);
        self.docker_ok(&args).await.map(drop)
    }
}

struct Streamed {
    child: Child,
    stdout: Split<BufReader<ChildStdout>>,
    errors: Option<JoinHandle<std::io::Result<Vec<u8>>>>,
    feeding: Option<JoinHandle<std::io::Result<()>>>,
}

#[async_trait]
impl Lines for Streamed {
    async fn next_line(&mut self) -> Result<Option<String>, Error> {
        let line = self
            .stdout
            .next_segment()
            .await
            .map_err(|err| Error::Backend(format!("read the output of the command: {err}")))?;
        Ok(line.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
    }

    async fn finish(&mut self) -> Result<Exec, Error> {
        let waiting = |err: String| Error::Backend(format!("wait for the command to end: {err}"));
        let status = self
            .child
            .wait()
            .await
            .map_err(|e| waiting(e.to_string()))?;
        let mut output = String::new();
        if let Some(errors) = self.errors.take() {
            let bytes = errors
                .await
                .map_err(|e| waiting(e.to_string()))?
                .map_err(|e| waiting(e.to_string()))?;
            output = String::from_utf8_lossy(&bytes).into_owned();
        }
        if let Some(feeding) = self.feeding.take()
            && let Err(err) = feeding.await.map_err(|e| waiting(e.to_string()))?
        {
            output.push_str(&format!("the input was not all read: {err}\n"));
        }
        Ok(Exec {
            success: status.success(),
            output,
        })
    }
}

#[async_trait]
impl Sandbox for Container {
    async fn create(&self, spec: &SandboxSpec) -> Result<String, Error> {
        let name = format!("fb-wb-{}", Uuid::new_v4().simple());
        let cleanup = Cleanup::new(&self.docker, &name);
        self.docker_ok(&run_args(&name, &spec.image, self, &spec.agent_homes))
            .await?;
        let configured = async {
            self.as_root(&name, &network_base()).await?;
            self.allow(&name, &spec.domains).await
        }
        .await;
        if let Err(err) = configured {
            match self.destroy(&name).await {
                Ok(()) => cleanup.disarm(),
                Err(removal) => {
                    tracing::error!(container = %name, error = %removal, "removing a half-configured container failed");
                }
            }
            return Err(err);
        }
        cleanup.disarm();
        Ok(name)
    }

    async fn allow(&self, id: &str, domains: &[String]) -> Result<(), Error> {
        self.as_root(id, &network_allow(domains)?).await
    }

    async fn copy_in(&self, id: &str, from: &Path) -> Result<(), Error> {
        let source = format!("{}/.", from.display());
        self.docker_ok(&strings(&["cp", &source, &format!("{id}:{WORKDIR}")]))
            .await?;
        self.as_root(id, &format!("chown -R {USER}:{USER} {WORKDIR}"))
            .await
    }

    async fn exec(&self, id: &str, command: &str) -> Result<Exec, Error> {
        let out = self.docker(&exec_args(id, USER, command, false)).await?;
        let mut output = String::from_utf8_lossy(&out.stdout).into_owned();
        output.push_str(&String::from_utf8_lossy(&out.stderr));
        Ok(Exec {
            success: out.status.success(),
            output,
        })
    }

    async fn spawn(&self, id: &str, command: &str) -> Result<(), Error> {
        self.docker_ok(&exec_args(id, USER, command, true))
            .await
            .map(drop)
    }

    async fn stream(
        &self,
        id: &str,
        command: &str,
        input: &str,
        env: &[(String, String)],
    ) -> Result<Box<dyn Lines>, Error> {
        let names: Vec<String> = env.iter().map(|(name, _)| name.clone()).collect();
        let args = stream_args(id, command, &names);
        let failed = |what: &str, err: std::io::Error| {
            Error::Backend(format!("{} exec {what}: {err}", self.docker))
        };
        let mut child = Command::new(&self.docker)
            .args(&args)
            .envs(env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|err| failed("did not start", err))?;
        let (Some(mut stdin), Some(stdout), Some(mut stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(Error::Backend(format!("{} exec has no pipes", self.docker)));
        };
        let input = input.to_owned();
        let feeding = tokio::spawn(async move { stdin.write_all(input.as_bytes()).await });
        let errors = tokio::spawn(async move {
            let mut text = Vec::new();
            stderr.read_to_end(&mut text).await.map(|_| text)
        });
        Ok(Box::new(Streamed {
            child,
            stdout: BufReader::new(stdout).split(b'\n'),
            errors: Some(errors),
            feeding: Some(feeding),
        }))
    }

    async fn port_open(&self, id: &str, port: u16) -> Result<bool, Error> {
        let probe = format!("echo > /dev/tcp/127.0.0.1/{port}");
        let args = strings(&["exec", "-u", USER, id, "bash", "-c", &probe]);
        Ok(self.docker(&args).await?.status.success())
    }

    async fn address(&self, id: &str, port: u16) -> Result<SocketAddr, Error> {
        let key = (id.to_owned(), port);
        let mut tunnels = self.tunnels.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(tunnel) = tunnels.get(&key)
            && !tunnel.task.is_finished()
        {
            return Ok(tunnel.address);
        }
        let opening = |err: std::io::Error| {
            Error::Backend(format!(
                "open a preview tunnel to port {port} of {id}: {err}"
            ))
        };
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(opening)?;
        listener.set_nonblocking(true).map_err(opening)?;
        let address = listener.local_addr().map_err(opening)?;
        let listener = TcpListener::from_std(listener).map_err(opening)?;
        let task = tokio::spawn(tunnel(self.docker.clone(), id.to_owned(), port, listener));
        tunnels.insert(key, Tunnel { address, task });
        Ok(address)
    }

    async fn open_terminal(
        &self,
        id: &str,
        command: &str,
        env: &[(String, String)],
        size: TerminalSize,
    ) -> Result<Box<dyn Terminal>, Error> {
        let names: Vec<String> = env.iter().map(|(name, _)| name.clone()).collect();
        let args = terminal_args(id, command, &names);
        Ok(Box::new(PtyTerminal::open(&self.docker, &args, env, size)?))
    }

    async fn running(&self, id: &str) -> Result<bool, Error> {
        let args = strings(&["container", "inspect", "-f", "{{.State.Running}}", id]);
        let out = self.docker(&args).await?;
        if out.status.success() {
            return running_state(&String::from_utf8_lossy(&out.stdout));
        }
        if String::from_utf8_lossy(&out.stderr).contains("No such container") {
            return Ok(false);
        }
        Err(failed(&self.docker, &args, &out))
    }

    async fn pause(&self, id: &str) -> Result<(), Error> {
        self.docker_ok(&strings(&["pause", id])).await.map(drop)
    }

    async fn resume(&self, id: &str) -> Result<(), Error> {
        self.docker_ok(&strings(&["unpause", id])).await.map(drop)
    }

    async fn destroy(&self, id: &str) -> Result<(), Error> {
        self.tunnels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(sandbox, _), tunnel| {
                let keep = sandbox != id;
                if !keep {
                    tunnel.task.abort();
                }
                keep
            });
        let args = strings(&["rm", "-f", id]);
        let out = self.docker(&args).await?;
        let stderr = String::from_utf8_lossy(&out.stderr);
        if out.status.success() || stderr.contains("No such container") {
            return Ok(());
        }
        Err(failed(&self.docker, &args, &out))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case("github.com", true)]
    #[case("api.githubcopilot.com", true)]
    #[case("registry.npmjs.org", true)]
    #[case("a-b.example", true)]
    #[case("localhost", true)]
    #[case("", false)]
    #[case(".example.com", false)]
    #[case("example.com.", false)]
    #[case("-a.example", false)]
    #[case("a-.example", false)]
    #[case("a..example", false)]
    #[case("Example.com", false)]
    #[case("a b.example", false)]
    #[case("a;rm -rf.example", false)]
    #[case("$(id).example", false)]
    #[case("a_b.example", false)]
    #[case("é.example", false)]
    fn domain_validation(#[case] domain: &str, #[case] valid: bool) {
        assert_eq!(valid_domain(domain), valid, "{domain:?}");
    }

    #[rstest]
    #[case("true\n", Some(true))]
    #[case("false\n", Some(false))]
    #[case("", None)]
    #[case("running", None)]
    fn the_state_docker_gives_is_read(#[case] inspected: &str, #[case] running: Option<bool>) {
        assert_eq!(running_state(inspected).ok(), running, "{inspected:?}");
    }

    #[test]
    fn a_domain_is_at_most_253_characters_and_labels_63() {
        let label = "a".repeat(63);
        assert!(valid_domain(&format!("{label}.{label}.{label}.com")));
        assert!(!valid_domain(&"a".repeat(64)));
        assert!(!valid_domain(&format!(
            "{label}.{label}.{label}.{label}.com"
        )));
    }

    #[test]
    fn an_agent_home_is_a_named_volume_mounted_in_the_home_of_the_user() {
        let homes = [AgentHome {
            volume: "forgebox-claude-abc".into(),
            path: "/home/forge/.claude".into(),
        }];
        let args = run_args("fb-wb-1", "img:1", &Container::default(), &homes);
        let mounts: Vec<&str> = args
            .windows(2)
            .filter(|pair| pair[0] == "-v")
            .map(|pair| pair[1].as_str())
            .collect();
        assert_eq!(mounts, ["forgebox-claude-abc:/home/forge/.claude"]);
        let image = args.iter().position(|a| a == "img:1").unwrap();
        let mount = args.iter().position(|a| a == "-v").unwrap();
        assert!(mount < image, "mounts come before the image: {args:?}");
        assert!(
            run_args("fb-wb-1", "img:1", &Container::default(), &[])
                .iter()
                .all(|a| a != "-v")
        );
    }

    #[test]
    fn run_starts_a_labelled_limited_init_container_that_sleeps() {
        let args = run_args("fb-wb-1", "img:1", &Container::default(), &[]);
        assert_eq!(args[0], "run");
        for needed in [
            "-d",
            "--init",
            "--name",
            "fb-wb-1",
            "--cap-add",
            "NET_ADMIN",
            "--label",
            "forgebox.workbench=1",
            "--memory",
            "4g",
            "--cpus",
            "2",
            "--pids-limit",
            "--cap-drop",
            "ALL",
            "--security-opt",
            "no-new-privileges",
        ] {
            assert!(args.iter().any(|a| a == needed), "{needed} in {args:?}");
        }
        let added: Vec<&str> = args
            .windows(2)
            .filter(|pair| pair[0] == "--cap-add")
            .map(|pair| pair[1].as_str())
            .collect();
        assert_eq!(
            added,
            [
                "NET_ADMIN",
                "CHOWN",
                "DAC_OVERRIDE",
                "FOWNER",
                "SETUID",
                "SETGID"
            ]
        );
        assert_eq!(&args[args.len() - 3..], ["img:1", "sleep", "infinity"]);
    }

    #[test]
    fn exec_runs_as_the_user_in_the_workspace_through_a_login_shell() {
        let args = exec_args("box", "forge", "npm ci", false);
        assert_eq!(
            args,
            [
                "exec",
                "-u",
                "forge",
                "-w",
                "/workspace",
                "box",
                "sh",
                "-lc",
                "exec 2>&1; npm ci"
            ]
        );
        let detached = exec_args("box", "forge", "npm run dev", true);
        assert_eq!(detached[..2], ["exec", "-d"]);
        assert_eq!(
            detached.last().unwrap(),
            "exec >/tmp/run.log 2>&1; npm run dev"
        );
    }

    #[test]
    fn a_command_is_one_argument_never_split() {
        let args = exec_args("box", "forge", "echo a; echo 'b c'", false);
        assert_eq!(args.last().unwrap(), "exec 2>&1; echo a; echo 'b c'");
    }

    #[test]
    fn the_terminal_passes_variable_names_never_values() {
        let args = terminal_args("box", "copilot", &["GH_TOKEN".into()]);
        assert_eq!(
            args,
            [
                "exec",
                "-it",
                "-u",
                "forge",
                "-w",
                "/workspace",
                "-e",
                "GH_TOKEN",
                "box",
                "sh",
                "-lc",
                "copilot"
            ]
        );
        assert!(!args.iter().any(|a| a.contains('=')));
    }

    #[test]
    fn a_tunnel_runs_a_bash_pipe_to_the_loopback_port_as_the_user() {
        let args = tunnel_args("box", 3000);
        assert_eq!(
            args[..7],
            ["exec", "-i", "-u", "forge", "box", "bash", "-c"]
        );
        assert!(args[7].contains("/dev/tcp/127.0.0.1/3000"));
    }

    #[test]
    fn the_base_policy_drops_everything_but_loopback_replies_and_dns() {
        let script = network_base();
        for needed in [
            "iptables -P OUTPUT DROP",
            "ip6tables -P OUTPUT DROP",
            "-o lo -j ACCEPT",
            "--state ESTABLISHED,RELATED -j ACCEPT",
            "-p udp -d \"$ns\" --dport 53 -j ACCEPT",
            "-p tcp -d \"$ns\" --dport 53 -j ACCEPT",
            "/etc/resolv.conf",
        ] {
            assert!(script.contains(needed), "{needed} in {script}");
        }
    }

    #[test]
    fn the_base_policy_ends_by_refusing_what_it_does_not_accept() {
        let run = run_script(&firewall("none", "-P OUTPUT DROP"), &network_base());
        let appended: Vec<&str> = run
            .log
            .lines()
            .filter(|line| line.contains(" -A OUTPUT "))
            .collect();
        assert_eq!(
            appended[appended.len() - 3..],
            [
                "iptables -A OUTPUT -p tcp -j REJECT --reject-with tcp-reset",
                "iptables -A OUTPUT -j REJECT",
                "ip6tables -A OUTPUT -j REJECT",
            ]
        );
    }

    #[test]
    fn allowing_domains_accepts_the_addresses_they_resolve_to() {
        let script = network_allow(&["github.com".into(), "registry.npmjs.org".into()]).unwrap();
        assert!(script.contains("getent ahostsv4 github.com"));
        assert!(script.contains("getent ahostsv4 registry.npmjs.org"));
        assert!(script.contains("iptables -I OUTPUT -d"));
        assert_eq!(network_allow(&[]).unwrap(), "");
    }

    #[test]
    fn a_domain_that_could_inject_a_command_is_refused() {
        let err = network_allow(&["github.com; reboot".into()]).unwrap_err();
        assert!(matches!(err, Error::Backend(_)));
    }

    struct Run {
        success: bool,
        log: String,
    }

    fn run_script(prelude: &str, script: &str) -> Run {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let full = format!("LOG={}; {prelude}\n{script}", log.display());
        let status = std::process::Command::new("sh")
            .arg("-c")
            .arg(full)
            .stderr(Stdio::null())
            .status()
            .unwrap();
        Run {
            success: status.success(),
            log: std::fs::read_to_string(&log).unwrap_or_default(),
        }
    }

    fn firewall(fail: &str, policy: &str) -> String {
        format!(
            "iptables() {{ echo \"iptables $*\" >> \"$LOG\"; case \"$*\" in \"{fail}\") return 1;; \"-S OUTPUT\") echo \"{policy}\";; esac; }}\n\
             ip6tables() {{ echo \"ip6tables $*\" >> \"$LOG\"; case \"$*\" in \"-S OUTPUT\") echo \"{policy}\";; esac; }}"
        )
    }

    #[rstest]
    #[case("-F OUTPUT")]
    #[case("-P OUTPUT DROP")]
    #[case("-A OUTPUT -o lo -j ACCEPT")]
    fn a_failing_firewall_command_fails_the_base_policy(#[case] failing: &str) {
        let run = run_script(&firewall(failing, "-P OUTPUT DROP"), &network_base());
        assert!(!run.success, "{}", run.log);
    }

    #[test]
    fn a_base_policy_that_does_not_end_in_drop_fails() {
        let run = run_script(&firewall("none", "-P OUTPUT ACCEPT"), &network_base());
        assert!(!run.success, "{}", run.log);
    }

    #[test]
    fn a_base_policy_that_ends_in_drop_succeeds_and_pins_dns_to_the_resolvers() {
        let run = run_script(&firewall("none", "-P OUTPUT DROP"), &network_base());
        assert!(run.success, "{}", run.log);
        assert!(
            !run.log.contains("--dport 53 -j ACCEPT\n") || run.log.contains("-d "),
            "{}",
            run.log
        );
        assert!(
            !run.log
                .lines()
                .any(|line| line.contains("--dport 53") && !line.contains(" -d ")),
            "{}",
            run.log
        );
    }

    #[test]
    fn a_domain_that_does_not_resolve_fails_the_allowance() {
        let prelude = format!(
            "{}\ngetent() {{ return 0; }}",
            firewall("none", "-P OUTPUT DROP")
        );
        let script = network_allow(&["example.com".into()]).unwrap();
        let run = run_script(&prelude, &script);
        assert!(!run.success, "{}", run.log);
    }

    #[test]
    fn a_failing_accept_rule_fails_the_allowance() {
        let prelude = format!(
            "{}\ngetent() {{ echo '93.184.216.34 STREAM example.com'; }}",
            firewall("-I OUTPUT -d 93.184.216.34 -j ACCEPT", "-P OUTPUT DROP")
        );
        let script = network_allow(&["example.com".into()]).unwrap();
        assert!(!run_script(&prelude, &script).success);
    }

    #[test]
    fn a_resolved_domain_gets_one_accept_rule_per_address() {
        let prelude = format!(
            "{}\ngetent() {{ printf '1.1.1.1 STREAM a\\n2.2.2.2 STREAM a\\n1.1.1.1 DGRAM a\\n'; }}",
            firewall("none", "-P OUTPUT DROP")
        );
        let script = network_allow(&["example.com".into()]).unwrap();
        let run = run_script(&prelude, &script);
        assert!(run.success, "{}", run.log);
        assert_eq!(run.log.matches("-I OUTPUT -d 1.1.1.1 -j ACCEPT").count(), 1);
        assert_eq!(run.log.matches("-I OUTPUT -d 2.2.2.2 -j ACCEPT").count(), 1);
    }

    #[tokio::test]
    async fn an_abandoned_creation_removes_its_container() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("fb-wb-marker");
        std::fs::write(&marker, "x").unwrap();
        drop(Cleanup::new("env", marker.to_str().unwrap()));
        for _ in 0..200 {
            if !marker.exists() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("the abandoned container was not removed");
    }

    #[tokio::test]
    async fn a_finished_creation_keeps_its_container() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("fb-wb-marker");
        std::fs::write(&marker, "x").unwrap();
        Cleanup::new("env", marker.to_str().unwrap()).disarm();
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert!(marker.exists());
    }

    fn fake_docker(dir: &std::path::Path, destroy_fails: bool) -> (String, std::path::PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let log = dir.join("calls.log");
        let script = dir.join("docker");
        let remove = if destroy_fails {
            "echo 'daemon unreachable' >&2; exit 1"
        } else {
            "exit 0"
        };
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\n[ \"$1\" = probe ] && exit 0\necho \"$1\" >> {log}\ncase \"$1\" in\n  run) exit 0;;\n  exec) echo 'configuration failed' >&2; exit 1;;\n  rm) {remove};;\nesac\n",
                log = log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        crate::executable(&script);
        (script.to_str().unwrap().to_owned(), log)
    }

    async fn removals(log: &std::path::Path, expected: usize) -> usize {
        for _ in 0..200 {
            let seen = std::fs::read_to_string(log)
                .unwrap_or_default()
                .lines()
                .filter(|line| *line == "rm")
                .count();
            if seen >= expected {
                return seen;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        0
    }

    #[tokio::test]
    async fn a_container_that_cannot_be_removed_after_a_failed_setup_is_removed_again() {
        let dir = tempfile::tempdir().unwrap();
        let (docker, log) = fake_docker(dir.path(), true);
        let container = Container {
            docker,
            ..Container::default()
        };
        let created = container
            .create(&SandboxSpec {
                image: "img".into(),
                domains: Vec::new(),
                agent_homes: Vec::new(),
            })
            .await;
        assert!(created.is_err());
        assert_eq!(removals(&log, 2).await, 2);
    }

    #[rstest]
    #[case::exits_non_zero(true, &["exec failed (exit status: 1): configuration failed"])]
    #[case::does_not_start(
        false,
        &["/nonexistent/fb-docker run did not start", "No such file or directory"]
    )]
    #[tokio::test]
    async fn a_failed_docker_command_names_the_command_its_status_and_its_output(
        #[case] runs: bool,
        #[case] expected: &[&str],
    ) {
        let dir = tempfile::tempdir().unwrap();
        let docker = if runs {
            fake_docker(dir.path(), false).0
        } else {
            "/nonexistent/fb-docker".to_owned()
        };
        let container = Container {
            docker,
            ..Container::default()
        };
        let err = container
            .create(&SandboxSpec {
                image: "img".into(),
                domains: Vec::new(),
                agent_homes: Vec::new(),
            })
            .await
            .unwrap_err()
            .to_string();
        for fragment in expected {
            assert!(err.contains(fragment), "{fragment:?} in {err:?}");
        }
    }

    fn scripted_docker(dir: &std::path::Path, script: &str) -> Container {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("docker");
        std::fs::write(
            &path,
            format!("#!/bin/sh\n[ \"$1\" = probe ] && exit 0\n{script}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        crate::executable(&path);
        Container {
            docker: path.to_str().unwrap().to_owned(),
            ..Container::default()
        }
    }

    #[rstest]
    #[case(0, true)]
    #[case(3, false)]
    #[tokio::test]
    async fn a_stream_gives_the_input_to_the_command_and_its_lines_back(
        #[case] code: i32,
        #[case] success: bool,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let script = format!("echo \"$1 $2 $3 $4\"; cat; echo; echo oops >&2; exit {code}");
        let container = scripted_docker(dir.path(), &script);

        let mut lines = container
            .stream("box", "agent", "first\nsecond", &[])
            .await
            .unwrap();
        let mut got = Vec::new();
        while let Some(line) = lines.next_line().await.unwrap() {
            got.push(line);
        }
        let end = lines.finish().await.unwrap();

        assert_eq!(got, ["exec -i -u forge", "first", "second"]);
        assert_eq!(end.success, success);
        assert_eq!(end.output, "oops\n");
    }

    #[tokio::test]
    async fn a_sandbox_is_paused_and_resumed_by_docker() {
        let dir = tempfile::tempdir().unwrap();
        let (docker, log) = fake_docker(dir.path(), false);
        let container = Container {
            docker,
            ..Container::default()
        };

        container.pause("box").await.unwrap();
        container.resume("box").await.unwrap();

        assert_eq!(std::fs::read_to_string(log).unwrap(), "pause\nunpause\n");
    }

    #[tokio::test]
    async fn destroying_after_a_panic_still_closes_the_tunnels_of_the_container() {
        let dir = tempfile::tempdir().unwrap();
        let (docker, _) = fake_docker(dir.path(), false);
        let container = Container {
            docker,
            ..Container::default()
        };
        let task = tokio::spawn(std::future::pending::<()>());
        container.tunnels.lock().unwrap().insert(
            ("box".into(), 3000),
            Tunnel {
                address: "127.0.0.1:1".parse().unwrap(),
                task,
            },
        );
        let tunnels = Arc::clone(&container.tunnels);
        let poisoned = std::thread::spawn(move || {
            let _held = tunnels.lock().unwrap();
            panic!("poison the tunnels");
        })
        .join();
        assert!(poisoned.is_err());

        container.destroy("box").await.unwrap();

        let left = container
            .tunnels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len();
        assert_eq!(left, 0);
    }

    #[tokio::test]
    async fn a_container_removed_after_a_failed_setup_is_not_removed_twice() {
        let dir = tempfile::tempdir().unwrap();
        let (docker, log) = fake_docker(dir.path(), false);
        let container = Container {
            docker,
            ..Container::default()
        };
        let created = container
            .create(&SandboxSpec {
                image: "img".into(),
                domains: Vec::new(),
                agent_homes: Vec::new(),
            })
            .await;
        assert!(created.is_err());
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(removals(&log, 1).await, 1);
        assert_eq!(
            std::fs::read_to_string(&log)
                .unwrap()
                .lines()
                .filter(|line| *line == "rm")
                .count(),
            1
        );
    }
}
