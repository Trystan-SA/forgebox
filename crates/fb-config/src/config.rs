use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_norway::Value as Yaml;

use crate::duration::serde_go;

const DEFAULT_HEADER: &str =
    "# ForgeBox configuration\n# See https://docs.forgebox.dev/configuration for all options\n\n";

/// Settings of one provider or channel (free-form key/value map).
pub type ProviderSettings = BTreeMap<String, serde_json::Value>;

/// Errors from loading or writing configuration.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The config file exists but could not be read.
    #[error("read config: {path}: {source}")]
    Read {
        /// File that failed to read.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The config file is not valid YAML or has mistyped values.
    #[error("parse config: {0}")]
    Parse(#[source] serde_norway::Error),
    /// The default config could not be serialized.
    #[error("marshal config: {0}")]
    Marshal(#[source] serde_norway::Error),
    /// The config file could not be written.
    #[error("write config: {path}: {source}")]
    Write {
        /// File that failed to write.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
}

/// Top-level ForgeBox configuration.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Gateway server.
    pub server: Server,
    /// Firecracker VM orchestrator.
    pub vm: Vm,
    /// Per-provider settings, keyed by provider name.
    pub providers: BTreeMap<String, ProviderSettings>,
    /// Per-channel settings, keyed by channel name.
    pub channels: BTreeMap<String, ProviderSettings>,
    /// Authentication.
    pub auth: Auth,
    /// Storage backend.
    pub storage: Storage,
    /// Observability.
    pub telemetry: Telemetry,
    /// Brain knowledge base.
    pub brain: Brain,
    pub workbench: Workbench,
}

/// Gateway server settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    /// HTTP listen address.
    pub listen: String,
    /// gRPC listen address.
    pub grpc_listen: String,
}

/// Firecracker VM orchestrator settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Vm {
    /// `"local"` (dev, no VMs) or `"firecracker"` (production).
    pub mode: String,
    /// Path to the Firecracker binary.
    pub firecracker_bin: String,
    /// Path to the kernel image.
    pub kernel: String,
    /// Path to the root filesystem image.
    pub rootfs: String,
    /// Number of pre-warmed VMs.
    pub pool_size: i64,
    /// Default memory per VM, in MB.
    pub default_memory_mb: i64,
    /// Default vCPUs per VM.
    pub default_vcpus: i64,
    /// Default task timeout.
    #[serde(with = "serde_go")]
    pub default_timeout: Duration,
    /// Whether VMs get network access.
    pub network_access: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workbench {
    pub backend: WorkbenchBackend,
    pub image: String,
    pub allowed_domains: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkbenchBackend {
    #[default]
    None,
    Container,
}

impl Default for Workbench {
    fn default() -> Self {
        Self {
            backend: WorkbenchBackend::None,
            image: "forgebox/workbench:latest".into(),
            allowed_domains: Vec::new(),
        }
    }
}

/// Authentication settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Auth {
    /// `"oidc"`, `"apikey"` or `"local"`.
    pub method: String,
    /// OpenID Connect settings; omitted from output when all empty.
    #[serde(skip_serializing_if = "Oidc::is_empty")]
    pub oidc: Oidc,
}

/// OpenID Connect settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Oidc {
    /// Issuer URL.
    pub issuer: String,
    /// OAuth client id.
    pub client_id: String,
    /// OAuth client secret.
    pub client_secret: String,
}

impl Oidc {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// PostgreSQL storage settings, shared with the brain feature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Storage {
    /// PostgreSQL connection string.
    pub dsn: String,
}

/// Observability settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Telemetry {
    /// OTLP exporter endpoint.
    pub otlp_endpoint: String,
    /// Whether metrics are enabled.
    pub metrics: bool,
    /// Whether traces are enabled.
    pub traces: bool,
}

/// Brain knowledge base embedding settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Brain {
    /// Default embedding provider.
    pub embedding_provider: String,
    /// Default embedding model.
    pub embedding_model: String,
    /// Cron expression for the dream job.
    pub dream_schedule: String,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            listen: ":8420".into(),
            grpc_listen: ":8421".into(),
        }
    }
}

impl Default for Vm {
    fn default() -> Self {
        Self {
            mode: "local".into(),
            firecracker_bin: "/usr/bin/firecracker".into(),
            kernel: "/var/lib/forgebox/vmlinux".into(),
            rootfs: "/var/lib/forgebox/rootfs.ext4".into(),
            pool_size: 5,
            default_memory_mb: 512,
            default_vcpus: 2,
            default_timeout: Duration::from_secs(300),
            network_access: false,
        }
    }
}

impl Default for Auth {
    fn default() -> Self {
        Self {
            method: "local".into(),
            oidc: Oidc::default(),
        }
    }
}

impl Default for Storage {
    fn default() -> Self {
        Self {
            dsn: "postgres://forgebox:forgebox@postgres:5432/forgebox?sslmode=disable".into(),
        }
    }
}

impl Default for Telemetry {
    fn default() -> Self {
        Self {
            otlp_endpoint: String::new(),
            metrics: true,
            traces: true,
        }
    }
}

impl Default for Brain {
    fn default() -> Self {
        Self {
            embedding_provider: String::new(),
            embedding_model: String::new(),
            dream_schedule: "0 2 * * *".into(),
        }
    }
}

/// Mirrors yaml.v3 decoding into pre-filled structs: a `null` section or
/// scalar keeps its default, a `null` provider/channel becomes an empty map.
fn normalize(root: Yaml) -> Yaml {
    let Yaml::Mapping(mut top) = root else {
        return root;
    };
    for key in ["server", "vm", "auth", "storage", "telemetry", "brain"] {
        if let Some(section) = top.get_mut(key) {
            drop_nulls(section);
        }
    }
    if let Some(Yaml::Mapping(auth)) = top.get_mut("auth")
        && let Some(oidc) = auth.get_mut("oidc")
    {
        drop_nulls(oidc);
    }
    for key in ["providers", "channels"] {
        match top.get_mut(key) {
            Some(Yaml::Null) => {
                top.remove(key);
            }
            Some(Yaml::Mapping(entries)) => {
                for (_, v) in entries.iter_mut() {
                    if v.is_null() {
                        *v = Yaml::Mapping(serde_norway::Mapping::new());
                    }
                }
            }
            _ => {}
        }
    }
    top.retain(|_, v| !v.is_null());
    Yaml::Mapping(top)
}

fn drop_nulls(section: &mut Yaml) {
    if let Yaml::Mapping(map) = section {
        map.retain(|_, v| !v.is_null());
    }
}

impl Config {
    /// Returns the built-in defaults.
    #[must_use]
    pub fn defaults() -> Self {
        Self::default()
    }

    /// Loads `path` over the defaults, then applies process environment overrides.
    ///
    /// A missing file yields the defaults plus environment overrides.
    ///
    /// # Errors
    ///
    /// [`Error::Read`] if the file exists but cannot be read, [`Error::Parse`]
    /// if it is not valid configuration YAML.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::load_with_env(path, |k| std::env::var(k).ok())
    }

    /// Like [`Config::load`] with an injectable environment lookup.
    ///
    /// # Errors
    ///
    /// Same as [`Config::load`].
    pub fn load_with_env(
        path: impl AsRef<Path>,
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, Error> {
        let path = path.as_ref();
        let mut cfg = Self::defaults();
        let data = match std::fs::read_to_string(path) {
            Ok(data) => data,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                cfg.apply_env_overrides_with(lookup);
                return Ok(cfg);
            }
            Err(source) => {
                return Err(Error::Read {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
        cfg.merge_yaml(&data)?;
        cfg.apply_env_overrides_with(lookup);
        Ok(cfg)
    }

    /// Parses YAML text over the defaults without touching the environment.
    ///
    /// # Errors
    ///
    /// [`Error::Parse`] on invalid YAML or mistyped values.
    pub fn from_yaml(data: &str) -> Result<Self, Error> {
        let mut cfg = Self::defaults();
        cfg.merge_yaml(data)?;
        Ok(cfg)
    }

    fn merge_yaml(&mut self, data: &str) -> Result<(), Error> {
        let root: Yaml = if data.trim().is_empty() {
            Yaml::Null
        } else {
            serde_norway::from_str(data).map_err(Error::Parse)?
        };
        if root.is_null() {
            return Ok(());
        }
        *self = serde_norway::from_value(normalize(root)).map_err(Error::Parse)?;
        Ok(())
    }

    /// Writes the default configuration to `path` (mode 0600 on Unix) with a header comment.
    ///
    /// # Errors
    ///
    /// [`Error::Marshal`] or [`Error::Write`].
    pub fn write_default(path: impl AsRef<Path>) -> Result<(), Error> {
        let path = path.as_ref();
        let body = serde_norway::to_string(&Self::defaults()).map_err(Error::Marshal)?;
        let write_err = |source| Error::Write {
            path: path.to_path_buf(),
            source,
        };
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600);
        }
        let mut file = opts.open(path).map_err(write_err)?;
        file.write_all(DEFAULT_HEADER.as_bytes())
            .and_then(|()| file.write_all(body.as_bytes()))
            .map_err(write_err)
    }

    /// Applies `FORGEBOX_*` and provider API key overrides from the process environment.
    pub fn apply_env_overrides(&mut self) {
        self.apply_env_overrides_with(|k| std::env::var(k).ok());
    }

    /// Applies environment overrides using `lookup`; empty values count as unset.
    pub fn apply_env_overrides_with(&mut self, lookup: impl Fn(&str) -> Option<String>) {
        let get = |key: &str| lookup(key).filter(|v| !v.is_empty());
        if let Some(v) = get("FORGEBOX_LISTEN") {
            self.server.listen = v;
        }
        if let Some(v) = get("FORGEBOX_GRPC_LISTEN") {
            self.server.grpc_listen = v;
        }
        if let Some(v) = get("FORGEBOX_OTLP_ENDPOINT") {
            self.telemetry.otlp_endpoint = v;
        }
        if let Some(v) = get("FORGEBOX_VM_MODE") {
            self.vm.mode = v;
        }
        if let Some(v) = get("FORGEBOX_DATABASE_URL")
            .or_else(|| get("DATABASE_URL"))
            .or_else(|| get("FORGEBOX_BRAIN_POSTGRES_DSN"))
        {
            self.storage.dsn = v;
        }
        for (name, env_key) in [
            ("anthropic", "ANTHROPIC_API_KEY"),
            ("openai", "OPENAI_API_KEY"),
            ("google", "GOOGLE_API_KEY"),
        ] {
            if let Some(v) = get(env_key) {
                self.providers
                    .entry(name.to_string())
                    .or_default()
                    .insert("api_key".to_string(), serde_json::Value::String(v));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn the_workbench_has_an_image_and_no_extra_domains_by_default() {
        let cfg = Config::from_yaml("").unwrap();
        assert_eq!(cfg.workbench.image, "forgebox/workbench:latest");
        assert!(cfg.workbench.allowed_domains.is_empty());
    }

    #[test]
    fn the_workbench_section_overrides_the_image_and_the_domains() {
        let cfg = Config::from_yaml(
            "workbench:\n  image: acme/wb:1\n  allowed_domains: [a.example, b.example]\n",
        )
        .unwrap();
        assert_eq!(cfg.workbench.image, "acme/wb:1");
        assert_eq!(cfg.workbench.allowed_domains, ["a.example", "b.example"]);
    }

    #[test]
    fn the_workbench_has_no_backend_unless_one_is_chosen() {
        let cfg = Config::from_yaml("").unwrap();
        assert_eq!(cfg.workbench.backend, WorkbenchBackend::None);
    }

    #[test]
    fn the_workbench_container_backend_is_chosen_in_the_file() {
        let cfg = Config::from_yaml("workbench:\n  backend: container\n").unwrap();
        assert_eq!(cfg.workbench.backend, WorkbenchBackend::Container);
    }

    #[test]
    fn an_unknown_workbench_backend_is_refused() {
        assert!(Config::from_yaml("workbench:\n  backend: docker\n").is_err());
    }

    #[test]
    fn defaults_match_go() {
        let cfg = Config::defaults();
        assert_eq!(cfg.server.listen, ":8420");
        assert_eq!(cfg.server.grpc_listen, ":8421");
        assert_eq!(cfg.vm.mode, "local");
        assert_eq!(cfg.vm.default_memory_mb, 512);
        assert_eq!(cfg.vm.default_vcpus, 2);
        assert_eq!(cfg.vm.default_timeout, Duration::from_secs(300));
        assert_eq!(cfg.vm.pool_size, 5);
        assert!(!cfg.vm.network_access);
        assert_eq!(cfg.auth.method, "local");
        assert!(cfg.telemetry.metrics);
        assert!(cfg.telemetry.traces);
        assert_eq!(cfg.brain.dream_schedule, "0 2 * * *");
        assert!(cfg.providers.is_empty());
        assert!(cfg.channels.is_empty());
    }

    #[test]
    fn load_nonexistent_file_uses_defaults() {
        let cfg = Config::load_with_env("/nonexistent/path/forgebox.yaml", env(&[])).unwrap();
        assert_eq!(cfg.server.listen, ":8420");
        assert_eq!(cfg, Config::defaults());
    }

    #[test]
    fn load_nonexistent_file_applies_env() {
        let cfg = Config::load_with_env(
            "/nonexistent/path/forgebox.yaml",
            env(&[("FORGEBOX_LISTEN", ":1")]),
        )
        .unwrap();
        assert_eq!(cfg.server.listen, ":1");
    }

    fn load_str(yaml: &str, env_pairs: &[(&str, &str)]) -> Result<Config, Error> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("forgebox.yaml");
        std::fs::write(&path, yaml).unwrap();
        Config::load_with_env(&path, env(env_pairs))
    }

    #[test]
    fn load_valid_yaml() {
        let cfg = load_str(
            "\nserver:\n  listen: \":9999\"\n  grpc_listen: \":9998\"\nvm:\n  mode: firecracker\n  pool_size: 10\n",
            &[],
        )
        .unwrap();
        assert_eq!(cfg.server.listen, ":9999");
        assert_eq!(cfg.server.grpc_listen, ":9998");
        assert_eq!(cfg.vm.mode, "firecracker");
        assert_eq!(cfg.vm.pool_size, 10);
        assert_eq!(cfg.vm.default_memory_mb, 512, "unset fields keep defaults");
    }

    #[test]
    fn load_malformed_yaml_returns_error() {
        let err = load_str(":\tinvalid: [[[", &[]).unwrap_err();
        assert!(err.to_string().contains("parse config"), "{err}");
    }

    #[test]
    fn load_edge_documents() {
        let cases: [(&str, bool); 6] = [
            ("", true),
            ("# only a comment\n", true),
            ("server:\nvm:\n  mode: ~\n", true),
            ("providers:\nchannels:\n", true),
            ("vm:\n  default_timeout: \"nonsense\"\n", false),
            ("vm:\n  default_timeout: 30\n", false),
        ];
        for (yaml, ok) in cases {
            let res = load_str(yaml, &[]);
            assert_eq!(res.is_ok(), ok, "{yaml:?}: {res:?}");
            if let Ok(cfg) = res {
                assert_eq!(cfg, Config::defaults(), "{yaml:?}");
            }
        }
    }

    #[test]
    fn load_duration_string() {
        let cfg = load_str("vm:\n  default_timeout: 1m30s\n", &[]).unwrap();
        assert_eq!(cfg.vm.default_timeout, Duration::from_secs(90));
    }

    #[test]
    fn env_overrides_file() {
        let cfg = load_str(
            "server:\n  listen: \":9999\"\n",
            &[("FORGEBOX_LISTEN", ":1234")],
        )
        .unwrap();
        assert_eq!(cfg.server.listen, ":1234");
    }

    #[test]
    fn apply_env_overrides_cases() {
        type Case = (&'static str, Vec<(&'static str, &'static str)>, fn(&Config));
        let cases: Vec<Case> = vec![
            ("FORGEBOX_LISTEN", vec![("FORGEBOX_LISTEN", ":1234")], |c| {
                assert_eq!(c.server.listen, ":1234");
            }),
            (
                "FORGEBOX_GRPC_LISTEN",
                vec![("FORGEBOX_GRPC_LISTEN", ":5678")],
                |c| assert_eq!(c.server.grpc_listen, ":5678"),
            ),
            (
                "FORGEBOX_OTLP_ENDPOINT",
                vec![("FORGEBOX_OTLP_ENDPOINT", "otel:4317")],
                |c| assert_eq!(c.telemetry.otlp_endpoint, "otel:4317"),
            ),
            (
                "FORGEBOX_VM_MODE",
                vec![("FORGEBOX_VM_MODE", "firecracker")],
                |c| assert_eq!(c.vm.mode, "firecracker"),
            ),
            (
                "DATABASE_URL",
                vec![("DATABASE_URL", "postgres://user:pass@host:5432/db")],
                |c| assert_eq!(c.storage.dsn, "postgres://user:pass@host:5432/db"),
            ),
            (
                "FORGEBOX_DATABASE_URL takes precedence over DATABASE_URL",
                vec![
                    ("FORGEBOX_DATABASE_URL", "postgres://primary"),
                    ("DATABASE_URL", "postgres://fallback"),
                ],
                |c| assert_eq!(c.storage.dsn, "postgres://primary"),
            ),
            (
                "DATABASE_URL takes precedence over brain DSN",
                vec![
                    ("DATABASE_URL", "postgres://fallback"),
                    ("FORGEBOX_BRAIN_POSTGRES_DSN", "postgres://brain"),
                ],
                |c| assert_eq!(c.storage.dsn, "postgres://fallback"),
            ),
            (
                "FORGEBOX_BRAIN_POSTGRES_DSN",
                vec![("FORGEBOX_BRAIN_POSTGRES_DSN", "postgres://brain")],
                |c| assert_eq!(c.storage.dsn, "postgres://brain"),
            ),
            (
                "empty value is unset",
                vec![
                    ("FORGEBOX_DATABASE_URL", ""),
                    ("DATABASE_URL", "postgres://x"),
                ],
                |c| assert_eq!(c.storage.dsn, "postgres://x"),
            ),
            (
                "ANTHROPIC_API_KEY sets provider",
                vec![("ANTHROPIC_API_KEY", "sk-ant-test")],
                |c| assert_eq!(c.providers["anthropic"]["api_key"], "sk-ant-test"),
            ),
            (
                "OPENAI_API_KEY sets provider",
                vec![("OPENAI_API_KEY", "sk-openai-test")],
                |c| assert_eq!(c.providers["openai"]["api_key"], "sk-openai-test"),
            ),
            (
                "GOOGLE_API_KEY sets provider",
                vec![("GOOGLE_API_KEY", "goog-test")],
                |c| assert_eq!(c.providers["google"]["api_key"], "goog-test"),
            ),
        ];
        for (name, pairs, verify) in cases {
            let mut cfg = Config::defaults();
            cfg.apply_env_overrides_with(env(&pairs));
            println!("case: {name}");
            verify(&cfg);
        }
    }

    #[test]
    fn api_key_keeps_other_provider_settings() {
        let mut cfg = Config::from_yaml("providers:\n  openai:\n    model: gpt-4o\n").unwrap();
        cfg.apply_env_overrides_with(env(&[("OPENAI_API_KEY", "k")]));
        assert_eq!(cfg.providers["openai"]["model"], "gpt-4o");
        assert_eq!(cfg.providers["openai"]["api_key"], "k");
    }

    #[test]
    fn write_default_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("forgebox.yaml");
        Config::write_default(&path).unwrap();

        let data = std::fs::read_to_string(&path).unwrap();
        assert!(data.contains("ForgeBox configuration"));
        assert!(data.contains("listen"));
        assert!(data.contains("default_timeout: 5m0s"), "{data}");
        assert!(!data.contains("oidc"), "{data}");

        let cfg = Config::load_with_env(&path, env(&[])).unwrap();
        assert_eq!(cfg.server.listen, ":8420");
        assert_eq!(cfg, Config::defaults());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn example_file_matches_go_behaviour() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../forgebox.example.yaml");
        let err = Config::load_with_env(&path, env(&[])).unwrap_err();
        assert!(err.to_string().contains("parse config"), "{err}");

        // Go rejects the example because `telemetry.metrics` is a map where
        // the struct wants a bool. Without the telemetry section it loads.
        let text = std::fs::read_to_string(&path).unwrap();
        let (head, _) = text.split_once("# -- Telemetry").unwrap();
        let cfg = Config::from_yaml(head).unwrap();

        assert_eq!(cfg.vm.mode, "local");
        assert_eq!(cfg.vm.kernel, "/var/lib/forgebox/vmlinux");
        assert_eq!(cfg.vm.rootfs, "/var/lib/forgebox/rootfs.ext4");
        assert_eq!(cfg.vm.firecracker_bin, "/usr/local/bin/firecracker");
        assert_eq!(cfg.vm.default_timeout, Duration::from_secs(300));
        assert_eq!(cfg.vm.pool_size, 5);
        assert_eq!(cfg.vm.default_memory_mb, 512);
        assert_eq!(cfg.vm.default_vcpus, 2);

        // The example uses keys the Go structs do not have (http_addr, cpus,
        // memory_mb, ...); Go ignores them, so defaults must remain.
        assert_eq!(cfg.server, Server::default());
        assert_eq!(cfg.storage, Storage::default());
        assert_eq!(cfg.telemetry, Telemetry::default());
        assert_eq!(cfg.brain, Brain::default());
        assert_eq!(cfg.auth.method, "local");
        assert_eq!(cfg.auth.oidc.issuer, "");

        assert_eq!(
            cfg.providers.keys().map(String::as_str).collect::<Vec<_>>(),
            ["anthropic", "ollama", "openai"]
        );
        assert_eq!(
            cfg.providers["anthropic"]["model"],
            "claude-sonnet-4-20250514"
        );
        assert_eq!(cfg.providers["anthropic"]["max_tokens"], 8192);
        assert_eq!(cfg.providers["anthropic"]["api_key"], "");
        assert_eq!(cfg.providers["openai"]["model"], "gpt-4o");
        assert_eq!(
            cfg.providers["ollama"]["endpoint"],
            "http://localhost:11434"
        );
        assert_eq!(
            cfg.channels.keys().map(String::as_str).collect::<Vec<_>>(),
            ["discord", "slack", "webhook"]
        );
        assert_eq!(cfg.channels["slack"]["enabled"], false);
        assert_eq!(cfg.channels["webhook"]["secret"], "");
    }
}
