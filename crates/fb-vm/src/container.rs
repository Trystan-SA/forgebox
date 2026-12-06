use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fb_workbench::{Error, Exec, Sandbox, SandboxSpec, Terminal, TerminalSize};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Command;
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
pub fn run_args(name: &str, image: &str, limits: &Container) -> Vec<String> {
    let mut args = strings(&["run", "-d", "--init", "--name", name]);
    args.extend(strings(&[
        "--cap-add",
        "NET_ADMIN",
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
        "iptables -F OUTPUT",
        "iptables -P OUTPUT DROP",
        "iptables -A OUTPUT -o lo -j ACCEPT",
        "iptables -A OUTPUT -m state --state ESTABLISHED,RELATED -j ACCEPT",
        "iptables -A OUTPUT -p udp --dport 53 -j ACCEPT",
        "iptables -A OUTPUT -p tcp --dport 53 -j ACCEPT",
        "ip6tables -P OUTPUT DROP",
    ]
    .join("\n")
}

pub fn network_allow(domains: &[String]) -> Result<String, Error> {
    let mut lines = Vec::new();
    for domain in domains {
        if !valid_domain(domain) {
            return Err(Error::Backend(format!("refused domain {domain:?}")));
        }
        lines.push(format!(
            "for ip in $(getent ahostsv4 {domain} | awk '{{print $1}}' | sort -u); do iptables -A OUTPUT -d \"$ip\" -j ACCEPT; done"
        ));
    }
    Ok(lines.join("\n"))
}

fn backend(err: impl std::fmt::Display) -> Error {
    Error::Backend(err.to_string())
}

async fn tunnel(docker: String, name: String, port: u16, listener: TcpListener) {
    while let Ok((client, _)) = listener.accept().await {
        tokio::spawn(carry(docker.clone(), name.clone(), port, client));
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
    let Ok(mut child) = spawned else {
        return;
    };
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return;
    };
    let mut remote = tokio::io::join(stdout, stdin);
    let _ = tokio::io::copy_bidirectional(&mut client, &mut remote).await;
}

impl Container {
    async fn docker(&self, args: &[String]) -> Result<std::process::Output, Error> {
        Command::new(&self.docker)
            .args(args)
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await
            .map_err(backend)
    }

    async fn docker_ok(&self, args: &[String]) -> Result<String, Error> {
        let out = self.docker(args).await?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned());
        }
        Err(Error::Backend(
            String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        ))
    }

    async fn as_root(&self, id: &str, script: &str) -> Result<(), Error> {
        if script.is_empty() {
            return Ok(());
        }
        let args = strings(&["exec", "-u", "root", id, "sh", "-c", script]);
        self.docker_ok(&args).await.map(drop)
    }
}

#[async_trait]
impl Sandbox for Container {
    async fn create(&self, spec: &SandboxSpec) -> Result<String, Error> {
        let name = format!("fb-wb-{}", Uuid::new_v4().simple());
        self.docker_ok(&run_args(&name, &spec.image, self)).await?;
        let configured = async {
            self.as_root(&name, &network_base()).await?;
            self.allow(&name, &spec.domains).await
        }
        .await;
        if let Err(err) = configured {
            let _ = self.destroy(&name).await;
            return Err(err);
        }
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

    async fn port_open(&self, id: &str, port: u16) -> Result<bool, Error> {
        let probe = format!("echo > /dev/tcp/127.0.0.1/{port}");
        let args = strings(&["exec", "-u", USER, id, "bash", "-c", &probe]);
        Ok(self.docker(&args).await?.status.success())
    }

    async fn address(&self, id: &str, port: u16) -> Result<SocketAddr, Error> {
        let key = (id.to_owned(), port);
        let mut tunnels = self.tunnels.lock().map_err(backend)?;
        if let Some(tunnel) = tunnels.get(&key)
            && !tunnel.task.is_finished()
        {
            return Ok(tunnel.address);
        }
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(backend)?;
        listener.set_nonblocking(true).map_err(backend)?;
        let address = listener.local_addr().map_err(backend)?;
        let listener = TcpListener::from_std(listener).map_err(backend)?;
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

    async fn destroy(&self, id: &str) -> Result<(), Error> {
        if let Ok(mut tunnels) = self.tunnels.lock() {
            tunnels.retain(|(sandbox, _), tunnel| {
                let keep = sandbox != id;
                if !keep {
                    tunnel.task.abort();
                }
                keep
            });
        }
        let out = self.docker(&strings(&["rm", "-f", id])).await?;
        let stderr = String::from_utf8_lossy(&out.stderr);
        if out.status.success() || stderr.contains("No such container") {
            return Ok(());
        }
        Err(Error::Backend(stderr.trim().to_owned()))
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
    fn run_starts_a_labelled_limited_init_container_that_sleeps() {
        let args = run_args("fb-wb-1", "img:1", &Container::default());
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
        ] {
            assert!(args.iter().any(|a| a == needed), "{needed} in {args:?}");
        }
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
            "-p udp --dport 53 -j ACCEPT",
            "-p tcp --dport 53 -j ACCEPT",
        ] {
            assert!(script.contains(needed), "{needed} in {script}");
        }
        assert!(!script.contains("-d "));
    }

    #[test]
    fn allowing_domains_accepts_the_addresses_they_resolve_to() {
        let script = network_allow(&["github.com".into(), "registry.npmjs.org".into()]).unwrap();
        assert!(script.contains("getent ahostsv4 github.com"));
        assert!(script.contains("getent ahostsv4 registry.npmjs.org"));
        assert!(script.contains("iptables -A OUTPUT -d"));
        assert_eq!(network_allow(&[]).unwrap(), "");
    }

    #[test]
    fn a_domain_that_could_inject_a_command_is_refused() {
        let err = network_allow(&["github.com; reboot".into()]).unwrap_err();
        assert!(matches!(err, Error::Backend(_)));
    }
}
