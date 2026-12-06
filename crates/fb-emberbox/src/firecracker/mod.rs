mod agent_client;
mod api;
#[cfg(test)]
mod fake;

use std::future::Future;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use nix::errno::Errno;
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use serde_json::Value;
use tokio::process::{Child, Command};
use tokio::sync::watch;
use tracing::{debug, info, warn};
use uuid::Uuid;

use crate::{AllocRequest, Backend, Error, ExecResult, Handle};

const SOCKET_INTERVAL: Duration = Duration::from_millis(25);
const AGENT_INTERVAL: Duration = Duration::from_millis(100);

pub const DEFAULT_BOOT_ARGS: &str =
    "console=ttyS0 reboot=k panic=1 pci=off i8042.noaux i8042.nomux i8042.nopnp i8042.dumbkbd";

#[derive(Debug, Clone)]
pub struct FirecrackerConfig {
    pub firecracker_binary: PathBuf,
    pub kernel_path: Option<PathBuf>,
    pub rootfs_path: Option<PathBuf>,
    pub rootfs_read_write: bool,
    pub kernel_boot_args: String,
    pub agent_port: u32,
    pub guest_cid: u32,
    pub default_memory_mb: u32,
    pub default_vcpus: u32,
    pub work_root: PathBuf,
    pub boot_timeout: Duration,
    pub stop_timeout: Duration,
}

impl Default for FirecrackerConfig {
    fn default() -> Self {
        Self {
            firecracker_binary: PathBuf::from("firecracker"),
            kernel_path: None,
            rootfs_path: None,
            rootfs_read_write: false,
            kernel_boot_args: DEFAULT_BOOT_ARGS.to_owned(),
            agent_port: 10000,
            guest_cid: 3,
            default_memory_mb: 128,
            default_vcpus: 1,
            work_root: std::env::temp_dir(),
            boot_timeout: Duration::from_secs(30),
            stop_timeout: Duration::from_secs(5),
        }
    }
}

impl FirecrackerConfig {
    fn validated(&self) -> Result<(&Path, &Path), Error> {
        match (&self.kernel_path, &self.rootfs_path) {
            (Some(kernel), Some(rootfs)) => Ok((kernel, rootfs)),
            (kernel, rootfs) => {
                let mut missing = Vec::new();
                if kernel.is_none() {
                    missing.push("kernel_path");
                }
                if rootfs.is_none() {
                    missing.push("rootfs_path");
                }
                Err(Error::MissingFields(missing.join(", ")))
            }
        }
    }
}

#[async_trait]
pub trait Launcher: Send + Sync {
    async fn launch(&self, api_path: &Path, log: std::fs::File) -> Result<Child, Error>;
}

pub struct ProcessLauncher {
    binary: PathBuf,
}

impl ProcessLauncher {
    #[must_use]
    pub fn new(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
        }
    }
}

#[async_trait]
impl Launcher for ProcessLauncher {
    async fn launch(&self, api_path: &Path, log: std::fs::File) -> Result<Child, Error> {
        let errors = log
            .try_clone()
            .map_err(|err| Error::Boot(format!("start firecracker: {err}")))?;
        Command::new(&self.binary)
            .arg("--api-sock")
            .arg(api_path)
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(errors))
            .process_group(0)
            .kill_on_drop(true)
            .spawn()
            .map_err(|err| Error::Boot(format!("start firecracker: {err}")))
    }
}

pub struct FirecrackerBackend {
    config: FirecrackerConfig,
    launcher: Arc<dyn Launcher>,
}

struct Vm {
    work_dir: PathBuf,
    uds_path: PathBuf,
    api_path: PathBuf,
    child: tokio::sync::Mutex<Option<Child>>,
}

impl Drop for Vm {
    fn drop(&mut self) {
        match std::fs::remove_dir_all(&self.work_dir) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                warn!(dir = %self.work_dir.display(), error = %err, "work dir of a dropped microVM not removed");
            }
        }
    }
}

impl FirecrackerBackend {
    #[must_use]
    pub fn new(config: FirecrackerConfig) -> Self {
        let launcher = Arc::new(ProcessLauncher::new(config.firecracker_binary.clone()));
        Self { config, launcher }
    }

    #[must_use]
    pub fn with_launcher(config: FirecrackerConfig, launcher: Arc<dyn Launcher>) -> Self {
        Self { config, launcher }
    }

    async fn drive_boot(
        &self,
        vm: &Vm,
        memory_mb: u32,
        vcpus: u32,
        progress: &watch::Sender<Progress>,
    ) -> Result<(), Error> {
        let (kernel, rootfs) = self.config.validated()?;
        api::wait_for_socket(&vm.api_path, SOCKET_INTERVAL, progress).await;
        let client = api::Client::new(&vm.api_path);
        let machine = api::MachineConfig {
            vcpu_count: vcpus,
            mem_size_mib: memory_mb,
        };
        put_step(
            progress,
            "set machine-config",
            client.machine_config(&machine),
        )
        .await?;
        let source = api::BootSource {
            kernel_image_path: kernel.display().to_string(),
            boot_args: self.config.kernel_boot_args.clone(),
        };
        put_step(progress, "set boot-source", client.boot_source(&source)).await?;
        let drive = api::Drive {
            drive_id: "rootfs".to_owned(),
            path_on_host: rootfs.display().to_string(),
            is_root_device: true,
            is_read_only: !self.config.rootfs_read_write,
        };
        put_step(progress, "set drive rootfs", client.drive(&drive)).await?;
        let vsock = api::Vsock {
            guest_cid: self.config.guest_cid,
            uds_path: vm.uds_path.display().to_string(),
        };
        put_step(progress, "set vsock", client.vsock(&vsock)).await?;
        put_step(progress, "start instance", client.start_instance()).await?;
        progress.send_replace(Progress::waiting(format!(
            "the agent never came up on vsock port {}",
            self.config.agent_port
        )));
        agent_client::wait_for_agent(
            &vm.uds_path,
            self.config.agent_port,
            AGENT_INTERVAL,
            progress,
        )
        .await;
        Ok(())
    }

    async fn terminate(&self, vm: &Vm) {
        let child = vm.child.lock().await.take();
        if let Some(mut child) = child {
            let group = child
                .id()
                .and_then(|pid| i32::try_from(pid).ok())
                .map(Pid::from_raw);
            if let Some(group) = group {
                signal_group(group, Signal::SIGTERM);
            }
            match tokio::time::timeout(self.config.stop_timeout, child.wait()).await {
                Ok(Ok(status)) => debug!(%status, "VMM exited"),
                Ok(Err(err)) => {
                    warn!(dir = %vm.work_dir.display(), error = %err, "waiting for the VMM after SIGTERM failed");
                }
                Err(_elapsed) => {
                    warn!(timeout = ?self.config.stop_timeout, "VMM did not exit after SIGTERM, sending SIGKILL");
                    if let Some(group) = group {
                        signal_group(group, Signal::SIGKILL);
                    }
                    if let Err(err) = child.wait().await {
                        warn!(dir = %vm.work_dir.display(), error = %err, "waiting for the VMM after SIGKILL failed");
                    }
                }
            }
        }
        if let Err(err) = tokio::fs::remove_dir_all(&vm.work_dir).await
            && err.kind() != std::io::ErrorKind::NotFound
        {
            warn!(dir = %vm.work_dir.display(), error = %err, "work dir of a destroyed microVM not removed");
        }
    }
}

fn step_error(step: &str, err: Error) -> Error {
    match err {
        Error::Api { .. } => err,
        other => Error::Boot(format!("{step}: {other}")),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Progress {
    waiting_for: String,
    last_error: Option<String>,
}

impl Progress {
    pub(crate) fn waiting(waiting_for: impl Into<String>) -> Self {
        Self {
            waiting_for: waiting_for.into(),
            last_error: None,
        }
    }

    pub(crate) fn failed_attempt(progress: &watch::Sender<Self>, err: impl std::fmt::Display) {
        let text = err.to_string();
        progress.send_modify(|now| now.last_error = Some(text));
    }

    fn timed_out(&self, limit: Duration) -> String {
        match &self.last_error {
            Some(err) => format!("{} within {limit:?}; last attempt: {err}", self.waiting_for),
            None => format!("{} within {limit:?}", self.waiting_for),
        }
    }
}

async fn put_step(
    progress: &watch::Sender<Progress>,
    step: &'static str,
    call: impl Future<Output = Result<(), Error>>,
) -> Result<(), Error> {
    progress.send_replace(Progress::waiting(format!("the VMM never answered {step}")));
    call.await.map_err(|err| step_error(step, err))
}

fn signal_group(group: Pid, signal: Signal) {
    match killpg(group, signal) {
        Ok(()) | Err(Errno::ESRCH) => {}
        Err(err) => {
            warn!(?signal, group = group.as_raw(), error = %err, "signal to the VMM group failed")
        }
    }
}

#[async_trait]
impl Backend for FirecrackerBackend {
    fn name(&self) -> &'static str {
        "firecracker"
    }

    async fn boot(&self, request: &AllocRequest) -> Result<Handle, Error> {
        self.config.validated()?;
        let id = Uuid::new_v4().to_string()[..12].to_owned();
        let memory_mb = request.memory_mb.unwrap_or(self.config.default_memory_mb);
        let vcpus = request.vcpus.unwrap_or(self.config.default_vcpus);
        let work_dir = self.config.work_root.join(format!("emberbox-fc-{id}"));
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&work_dir)
            .map_err(|err| Error::Boot(format!("create work dir: {err}")))?;
        let vm = Vm {
            api_path: work_dir.join("firecracker.sock"),
            uds_path: work_dir.join("vsock.sock"),
            work_dir,
            child: tokio::sync::Mutex::new(None),
        };
        let log = match std::fs::File::create(vm.work_dir.join("firecracker.log")) {
            Ok(log) => log,
            Err(err) => {
                self.terminate(&vm).await;
                return Err(Error::Boot(format!("create log file: {err}")));
            }
        };
        let started = Instant::now();
        info!(vm_id = %id, api_sock = %vm.api_path.display(), memory_mb, vcpus, "launching VMM");
        let child = match self.launcher.launch(&vm.api_path, log).await {
            Ok(child) => child,
            Err(err) => {
                self.terminate(&vm).await;
                return Err(err);
            }
        };
        *vm.child.lock().await = Some(child);
        let (progress, seen) = watch::channel(Progress::waiting(format!(
            "the VMM never opened its API socket {}",
            vm.api_path.display()
        )));
        let booted = tokio::time::timeout(
            self.config.boot_timeout,
            self.drive_boot(&vm, memory_mb, vcpus, &progress),
        )
        .await;
        match booted {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                self.terminate(&vm).await;
                return Err(err);
            }
            Err(_elapsed) => {
                self.terminate(&vm).await;
                let reason = seen.borrow().timed_out(self.config.boot_timeout);
                return Err(Error::Boot(reason));
            }
        }
        info!(vm_id = %id, agent_port = self.config.agent_port, boot_ms = started.elapsed().as_millis(), "microVM ready");
        if !request.env.is_empty() {
            warn!(vm_id = %id, env_count = request.env.len(), "env injection is not wired to the guest, values ignored");
        }
        Ok(Handle::new(id, vm))
    }

    async fn exec(
        &self,
        handle: &Handle,
        tool: &str,
        input: &Value,
        timeout: Option<Duration>,
    ) -> Result<ExecResult, Error> {
        let vm = handle.state::<Vm>().ok_or(Error::ForeignHandle {
            backend: "firecracker",
        })?;
        agent_client::call(&vm.uds_path, self.config.agent_port, tool, input, timeout).await
    }

    async fn destroy(&self, handle: &Handle) -> Result<(), Error> {
        let vm = handle.state::<Vm>().ok_or(Error::ForeignHandle {
            backend: "firecracker",
        })?;
        self.terminate(vm).await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rstest::rstest;
    use serde_json::json;

    use super::fake::{AgentMode, FakeVmm};
    use super::*;

    struct Rig {
        dir: tempfile::TempDir,
        backend: FirecrackerBackend,
        fake: Arc<FakeVmm>,
    }

    fn rig_with(fail_on: Option<&'static str>, agent: AgentMode, boot: Duration) -> Rig {
        let dir = tempfile::Builder::new().prefix("ebx-").tempdir().unwrap();
        let fake = FakeVmm::with(fail_on, agent);
        let config = FirecrackerConfig {
            kernel_path: Some(dir.path().join("k")),
            rootfs_path: Some(dir.path().join("r")),
            work_root: dir.path().to_owned(),
            boot_timeout: boot,
            stop_timeout: Duration::from_secs(2),
            ..FirecrackerConfig::default()
        };
        let backend = FirecrackerBackend::with_launcher(config, Arc::new(Arc::clone(&fake)));
        Rig { dir, backend, fake }
    }

    fn rig() -> Rig {
        rig_with(None, AgentMode::Answers, Duration::from_secs(10))
    }

    fn vm_dirs(dir: &Path) -> usize {
        std::fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("emberbox-fc-")
            })
            .count()
    }

    #[test]
    fn the_defaults_are_the_documented_ones() {
        let config = FirecrackerConfig::default();
        assert_eq!(config.agent_port, 10000);
        assert_eq!(config.guest_cid, 3);
        assert_eq!(config.default_memory_mb, 128);
        assert_eq!(config.default_vcpus, 1);
        assert_eq!(config.boot_timeout, Duration::from_secs(30));
        assert_eq!(config.stop_timeout, Duration::from_secs(5));
        assert!(!config.rootfs_read_write);
        assert_eq!(config.firecracker_binary, PathBuf::from("firecracker"));
        assert!(
            config
                .kernel_boot_args
                .starts_with("console=ttyS0 reboot=k panic=1 pci=off")
        );
    }

    #[rstest]
    #[case(None, None, "kernel_path, rootfs_path")]
    #[case(Some("/k"), None, "rootfs_path")]
    #[case(None, Some("/r"), "kernel_path")]
    #[tokio::test]
    async fn a_boot_without_its_paths_names_each_missing_one(
        #[case] kernel: Option<&str>,
        #[case] rootfs: Option<&str>,
        #[case] missing: &str,
    ) {
        let backend = FirecrackerBackend::new(FirecrackerConfig {
            kernel_path: kernel.map(PathBuf::from),
            rootfs_path: rootfs.map(PathBuf::from),
            ..FirecrackerConfig::default()
        });
        let err = backend.boot(&AllocRequest::default()).await.unwrap_err();
        assert!(
            matches!(&err, Error::MissingFields(found) if found == missing),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn a_handle_of_another_backend_is_refused() {
        let backend = FirecrackerBackend::new(FirecrackerConfig::default());
        let foreign = Handle::new("x", 1_u8);
        let err = backend
            .exec(&foreign, "any", &Value::Null, None)
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            Error::ForeignHandle {
                backend: "firecracker"
            }
        ));
        let err = backend.destroy(&foreign).await.unwrap_err();
        assert!(matches!(
            err,
            Error::ForeignHandle {
                backend: "firecracker"
            }
        ));
    }

    #[tokio::test]
    async fn a_boot_sends_the_api_calls_in_order_and_no_other() {
        let rig = rig();
        let request = AllocRequest {
            memory_mb: Some(256),
            vcpus: Some(2),
            ..AllocRequest::default()
        };
        let handle = rig.backend.boot(&request).await.unwrap();
        let puts = rig.fake.puts();
        let paths: Vec<&str> = puts.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "/machine-config",
                "/boot-source",
                "/drives/rootfs",
                "/vsock",
                "/actions"
            ]
        );
        let body = |index: usize| serde_json::from_slice::<Value>(&puts[index].1).unwrap();
        assert_eq!(body(0), json!({"vcpu_count": 2, "mem_size_mib": 256}));
        assert_eq!(body(1)["boot_args"], json!(DEFAULT_BOOT_ARGS));
        assert_eq!(body(2)["is_root_device"], json!(true));
        assert_eq!(body(2)["is_read_only"], json!(true));
        assert_eq!(body(3)["guest_cid"], json!(3));
        assert_eq!(body(4), json!({"action_type": "InstanceStart"}));
        rig.backend.destroy(&handle).await.unwrap();
    }

    #[tokio::test]
    async fn the_defaults_fill_what_the_request_leaves_out() {
        let rig = rig();
        let handle = rig.backend.boot(&AllocRequest::default()).await.unwrap();
        let puts = rig.fake.puts();
        assert_eq!(
            serde_json::from_slice::<Value>(&puts[0].1).unwrap(),
            json!({"vcpu_count": 1, "mem_size_mib": 128})
        );
        rig.backend.destroy(&handle).await.unwrap();
    }

    #[tokio::test]
    async fn a_tool_call_makes_a_round_trip_through_the_agent() {
        let rig = rig();
        let handle = rig.backend.boot(&AllocRequest::default()).await.unwrap();
        let result = rig
            .backend
            .exec(
                &handle,
                "echo",
                &json!({"x": 1}),
                Some(Duration::from_secs(5)),
            )
            .await
            .unwrap();
        assert!(!result.is_error);
        assert_eq!(result.content, "fake-agent:echo");
        rig.backend.destroy(&handle).await.unwrap();
    }

    #[tokio::test]
    async fn destroying_is_idempotent_and_removes_the_work_dir() {
        let rig = rig();
        let handle = rig.backend.boot(&AllocRequest::default()).await.unwrap();
        assert_eq!(vm_dirs(rig.dir.path()), 1);
        rig.backend.destroy(&handle).await.unwrap();
        assert_eq!(vm_dirs(rig.dir.path()), 0);
        rig.backend.destroy(&handle).await.unwrap();
    }

    #[tokio::test]
    async fn destroying_stops_the_vmm_process() {
        let rig = rig();
        let handle = rig.backend.boot(&AllocRequest::default()).await.unwrap();
        let vm = handle.state::<Vm>().unwrap();
        let pid = vm.child.lock().await.as_ref().and_then(Child::id).unwrap();
        rig.backend.destroy(&handle).await.unwrap();
        let alive = std::path::Path::new(&format!("/proc/{pid}")).exists();
        let zombie = std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .map(|stat| stat.contains(") Z"))
            .unwrap_or(false);
        assert!(!alive || zombie, "process {pid} is still running");
    }

    #[tokio::test]
    async fn a_refused_api_call_fails_the_boot_with_its_status_and_leaves_nothing() {
        let rig = rig_with(Some("/vsock"), AgentMode::Answers, Duration::from_secs(10));
        let err = rig
            .backend
            .boot(&AllocRequest::default())
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Api { status: 400, .. }), "{err:?}");
        assert_eq!(vm_dirs(rig.dir.path()), 0);
    }

    #[tokio::test]
    async fn an_agent_that_never_comes_up_fails_the_boot_at_the_timeout_and_leaves_nothing() {
        let rig = rig_with(None, AgentMode::Absent, Duration::from_millis(600));
        let err = rig
            .backend
            .boot(&AllocRequest::default())
            .await
            .unwrap_err();
        assert!(
            matches!(&err, Error::Boot(message) if message.contains("10000")),
            "{err:?}"
        );
        assert_eq!(vm_dirs(rig.dir.path()), 0);
    }

    #[tokio::test]
    async fn an_agent_that_refuses_the_connection_fails_the_boot_at_the_timeout() {
        let rig = rig_with(None, AgentMode::Refuses, Duration::from_millis(600));
        let err = rig
            .backend
            .boot(&AllocRequest::default())
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Boot(_)), "{err:?}");
        assert_eq!(vm_dirs(rig.dir.path()), 0);
    }

    struct Silent;

    #[async_trait]
    impl Launcher for Silent {
        async fn launch(&self, _api_path: &Path, _log: std::fs::File) -> Result<Child, Error> {
            Command::new("sleep")
                .arg("600")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .process_group(0)
                .spawn()
                .map_err(|err| Error::Boot(format!("silent vmm: {err}")))
        }
    }

    enum Vmm {
        Agent(AgentMode),
        Silent,
    }

    #[rstest]
    #[case::agent_absent(
        Vmm::Agent(AgentMode::Absent),
        &[
            "the agent never came up on vsock port 10000 within 600ms; last attempt: agent: dial vsock uds ",
            "No such file or directory",
        ]
    )]
    #[case::agent_refuses(
        Vmm::Agent(AgentMode::Refuses),
        &["the agent never came up on vsock port 10000 within 600ms; last attempt: agent: vsock CONNECT refused"]
    )]
    #[case::no_api_socket(
        Vmm::Silent,
        &[
            "the VMM never opened its API socket ",
            "within 600ms; last attempt: connect ",
            "No such file or directory",
        ]
    )]
    #[tokio::test]
    async fn a_boot_that_times_out_names_what_it_waited_for_and_the_last_error(
        #[case] vmm: Vmm,
        #[case] expected: &[&str],
    ) {
        let dir = tempfile::Builder::new().prefix("ebx-").tempdir().unwrap();
        let launcher: Arc<dyn Launcher> = match vmm {
            Vmm::Agent(mode) => Arc::new(FakeVmm::with(None, mode)),
            Vmm::Silent => Arc::new(Silent),
        };
        let config = FirecrackerConfig {
            kernel_path: Some(dir.path().join("k")),
            rootfs_path: Some(dir.path().join("r")),
            work_root: dir.path().to_owned(),
            boot_timeout: Duration::from_millis(600),
            stop_timeout: Duration::from_secs(2),
            ..FirecrackerConfig::default()
        };
        let backend = FirecrackerBackend::with_launcher(config, launcher);
        let err = backend
            .boot(&AllocRequest::default())
            .await
            .unwrap_err()
            .to_string();
        for fragment in expected {
            assert!(err.contains(fragment), "{fragment:?} in {err:?}");
        }
        assert_eq!(vm_dirs(dir.path()), 0);
    }

    #[tokio::test]
    async fn a_tool_call_that_outlasts_its_timeout_is_a_timeout_error() {
        let rig = rig();
        let handle = rig.backend.boot(&AllocRequest::default()).await.unwrap();
        rig.fake.stop();
        let err = rig
            .backend
            .exec(
                &handle,
                "echo",
                &Value::Null,
                Some(Duration::from_millis(200)),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::Timeout(_) | Error::Agent(_)),
            "{err:?}"
        );
        rig.backend.destroy(&handle).await.unwrap();
    }

    #[tokio::test]
    async fn the_env_of_the_request_is_not_delivered_but_does_not_fail_the_boot() {
        let rig = rig();
        let request = AllocRequest {
            env: std::collections::BTreeMap::from([("A".to_owned(), "b".to_owned())]),
            ..AllocRequest::default()
        };
        let handle = rig.backend.boot(&request).await.unwrap();
        let puts = rig.fake.puts();
        assert!(
            !puts
                .iter()
                .any(|(_, body)| String::from_utf8_lossy(body).contains('b')
                    && String::from_utf8_lossy(body).contains("\"A\""))
        );
        rig.backend.destroy(&handle).await.unwrap();
    }

    #[tokio::test]
    async fn the_work_dir_is_private_to_its_owner() {
        use std::os::unix::fs::PermissionsExt;

        let rig = rig();
        let handle = rig.backend.boot(&AllocRequest::default()).await.unwrap();
        let vm = handle.state::<Vm>().unwrap();
        let mode = std::fs::metadata(&vm.work_dir)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
        rig.backend.destroy(&handle).await.unwrap();
    }

    #[tokio::test]
    async fn a_boot_that_is_dropped_leaves_no_work_dir() {
        let rig = rig_with(None, AgentMode::Absent, Duration::from_secs(30));
        let outcome = tokio::time::timeout(
            Duration::from_millis(300),
            rig.backend.boot(&AllocRequest::default()),
        )
        .await;
        assert!(outcome.is_err());
        assert_eq!(vm_dirs(rig.dir.path()), 0);
    }

    #[tokio::test]
    async fn a_launched_process_is_killed_when_its_child_is_dropped() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::Builder::new().prefix("ebx-").tempdir().unwrap();
        let script = dir.path().join("fc");
        std::fs::write(&script, "#!/bin/sh\nexec sleep 600\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let log = std::fs::File::create(dir.path().join("log")).unwrap();
        let launcher = ProcessLauncher::new(&script);
        let mut launched = None;
        for _ in 0..50 {
            let log = log.try_clone().unwrap();
            match launcher.launch(&dir.path().join("api.sock"), log).await {
                Ok(child) => {
                    launched = Some(child);
                    break;
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        }
        let child = launched.unwrap();
        let pid = child.id().unwrap();
        drop(child);
        let gone = || {
            !std::path::Path::new(&format!("/proc/{pid}")).exists()
                || std::fs::read_to_string(format!("/proc/{pid}/stat"))
                    .is_ok_and(|stat| stat.contains(") Z"))
        };
        for _ in 0..200 {
            if gone() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("process {pid} survived the drop of its child");
    }

    #[tokio::test]
    async fn a_rootfs_is_writable_only_when_asked() {
        let dir = tempfile::Builder::new().prefix("ebx-").tempdir().unwrap();
        let fake = FakeVmm::new();
        let config = FirecrackerConfig {
            kernel_path: Some(dir.path().join("k")),
            rootfs_path: Some(dir.path().join("r")),
            rootfs_read_write: true,
            work_root: dir.path().to_owned(),
            ..FirecrackerConfig::default()
        };
        let backend = FirecrackerBackend::with_launcher(config, Arc::new(Arc::clone(&fake)));
        let handle = backend.boot(&AllocRequest::default()).await.unwrap();
        let drive = serde_json::from_slice::<Value>(&fake.puts()[2].1).unwrap();
        assert_eq!(drive["is_read_only"], json!(false));
        backend.destroy(&handle).await.unwrap();
    }
}
