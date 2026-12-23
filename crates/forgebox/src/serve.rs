use std::env::VarError;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use fb_config::Config;
use fb_engine::{Approvals, Engine, TaskOptions};
use fb_events::Bus;
use fb_gateway::{
    Dashboard, Deps, EventPublisher, Server, SharedApp, StoreAccounts, TaskDispatcher,
    TaskTokenResolver, Worker, WorkerConfig,
};
use fb_permissions::Checker;
use fb_plugins::Registry;
use fb_sdk::{TaskRecord, TaskStatus, TaskStore, UserStore};
use fb_storage::PgStore;
use fb_tasktoken::TokenStore;
use fb_vm::Orchestrator;
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

use crate::cli::Role;

const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(60 * 60);
const KEY_FILE_NAME: &str = "encryption.key";
const SHARED_CLIENT_ID: &str = "Iv23liFUmF1kIvfFHB28";
const SHARED_APP_SLUG: &str = "forgeboxai";
const MAINTENANCE_TIMEOUT: Duration = Duration::from_secs(5 * 60);

const BUS_BUFFER: usize = 0;

struct Base {
    cfg: Config,
    store: Arc<PgStore>,
    registry: Arc<Registry>,
    orchestrator: Arc<Orchestrator>,
}

fn load(config_path: &str) -> anyhow::Result<Config> {
    let cfg = Config::load(config_path).context("load config")?;
    if cfg.storage.dsn.is_empty() {
        bail!("storage DSN missing \u{2014} set FORGEBOX_DATABASE_URL or storage.dsn in config");
    }
    Ok(cfg)
}

async fn open(cfg: Config) -> anyhow::Result<Base> {
    let store = Arc::new(
        PgStore::connect(&cfg.storage.dsn)
            .await
            .context("open storage")?,
    );
    let registry = Arc::new(Registry::new());
    registry.load_builtins(&cfg).await.context("load plugins")?;
    let orchestrator = Arc::new(Orchestrator::new(&cfg.vm).context("init VM orchestrator")?);
    Ok(Base {
        cfg,
        store,
        registry,
        orchestrator,
    })
}

fn shutdown_on_signal() -> anyhow::Result<CancellationToken> {
    let token = CancellationToken::new();
    let mut sigint = signal(SignalKind::interrupt()).context("install SIGINT handler")?;
    let mut sigterm = signal(SignalKind::terminate()).context("install SIGTERM handler")?;
    let child = token.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = sigint.recv() => {}
            _ = sigterm.recv() => {}
        }
        tracing::info!("shutdown signal received");
        child.cancel();
    });
    Ok(token)
}

fn api_base_url(listen: &str) -> String {
    if listen.starts_with(':') {
        format!("http://127.0.0.1{listen}")
    } else {
        format!("http://{listen}")
    }
}

fn worker_id() -> String {
    let host = std::env::var("HOSTNAME").unwrap_or_else(|_| "forgebox".to_owned());
    format!("{host}-{}", uuid::Uuid::new_v4().simple())
}

const CLIENT_ID_VARIABLE: &str = "FORGEBOX_GITHUB_CLIENT_ID";
const APP_SLUG_VARIABLE: &str = "FORGEBOX_GITHUB_APP_SLUG";
const FIRST_PASSWORD_VARIABLE: &str = "FORGEBOX_FIRST_PASSWORD";

fn variable(name: &str, value: Result<String, VarError>) -> anyhow::Result<Option<String>> {
    match value {
        Ok(value) => Ok(Some(value)),
        Err(VarError::NotPresent) => Ok(None),
        Err(VarError::NotUnicode(_)) => Err(anyhow!("{name} is not valid UTF-8")),
    }
}

fn env_variable(name: &str) -> anyhow::Result<Option<String>> {
    variable(name, std::env::var(name))
}

fn shared_app(
    lookup: impl Fn(&str) -> anyhow::Result<Option<String>>,
) -> anyhow::Result<Option<SharedApp>> {
    Ok(SharedApp::from_parts(
        &lookup(CLIENT_ID_VARIABLE)?.unwrap_or_else(|| SHARED_CLIENT_ID.to_owned()),
        &lookup(APP_SLUG_VARIABLE)?.unwrap_or_else(|| SHARED_APP_SLUG.to_owned()),
    ))
}

fn dashboard() -> Option<Dashboard> {
    #[cfg(feature = "embed-dashboard")]
    {
        Some(Dashboard::Embedded)
    }
    #[cfg(not(feature = "embed-dashboard"))]
    {
        let found = Dashboard::from_dir(dashboard_dir(std::env::var_os(DASHBOARD_DIR_VARIABLE)));
        if found.is_none() {
            tracing::info!("dashboard not served: no web/build (set FORGEBOX_DASHBOARD_DIR)");
        }
        found
    }
}

#[cfg(not(feature = "embed-dashboard"))]
const DASHBOARD_DIR_VARIABLE: &str = "FORGEBOX_DASHBOARD_DIR";

#[cfg(not(feature = "embed-dashboard"))]
fn dashboard_dir(value: Option<std::ffi::OsString>) -> std::path::PathBuf {
    value.map_or_else(|| "web/build".into(), std::path::PathBuf::from)
}

async fn maintenance(shutdown: CancellationToken, tokens: Arc<TokenStore>) {
    let mut tick = tokio::time::interval(MAINTENANCE_INTERVAL);
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            _ = tick.tick() => {}
        }
        match tokio::time::timeout(MAINTENANCE_TIMEOUT, tokens.purge_expired()).await {
            Ok(Ok(0)) => {}
            Ok(Ok(purged)) => tracing::info!(purged, "task token cleanup"),
            Ok(Err(err)) => tracing::error!(error = %err, "task token cleanup failed"),
            Err(elapsed) => tracing::error!(
                error = %elapsed,
                timeout_secs = MAINTENANCE_TIMEOUT.as_secs(),
                "task token cleanup timed out"
            ),
        }
    }
}

pub async fn serve(config_path: &str, role: Role) -> anyhow::Result<()> {
    let cfg = load(config_path)?;
    let key_path = Path::new(config_path).with_file_name(KEY_FILE_NAME);
    let (secret_box, key_source) = fb_crypto::SecretBox::from_env_or_file(&key_path)
        .context(format!("load encryption key ({})", fb_crypto::ENV_KEY))?;
    let secret_box = Arc::new(secret_box);
    let base = open(cfg).await?;
    if let Err(err) = fb_telemetry::init(&base.cfg.telemetry) {
        tracing::warn!(error = %err, "telemetry init failed, continuing without");
    }
    match key_source {
        fb_crypto::KeySource::Env => {}
        fb_crypto::KeySource::File => {
            tracing::info!(path = %key_path.display(), "encryption key loaded from file");
        }
        fb_crypto::KeySource::Generated => tracing::warn!(
            path = %key_path.display(),
            "encryption key generated; back it up with the database or set {}",
            fb_crypto::ENV_KEY
        ),
    }
    let shutdown = shutdown_on_signal()?;

    let first_password = env_variable(FIRST_PASSWORD_VARIABLE)?.filter(|p| !p.is_empty());
    match base.store.count_users().await {
        Err(err) => tracing::warn!(error = %err, "failed to count users"),
        Ok(0) if first_password.is_some() => {
            tracing::info!(
                "no users found \u{2014} POST /api/v1/setup to create the first admin account"
            );
        }
        Ok(0) => tracing::warn!(
            "no users found and FORGEBOX_FIRST_PASSWORD is not set \u{2014} set it to enable first-time setup"
        ),
        Ok(_) => {}
    }
    if let Err(err) = base
        .registry
        .load_from_store(base.store.as_ref(), &secret_box)
        .await
    {
        tracing::warn!(error = %err, "failed to load DB-backed providers");
    }

    let tokens = Arc::new(TokenStore::new(&base.store));
    let approvals = Approvals::new(base.store.clone());
    let bus = Arc::new(
        Bus::start(&base.store, BUS_BUFFER)
            .await
            .context("start event bus")?,
    );

    tokio::spawn(maintenance(shutdown.clone(), tokens.clone()));

    let engine = Arc::new(Engine::new(fb_engine::Config {
        worker_id: worker_id(),
        queue: base.store.clone(),
        journal: base.store.clone(),
        registry: base.registry.clone(),
        sandbox: base.orchestrator.clone(),
        permissions: Arc::new(Checker::new(base.cfg.auth.clone(), base.store.clone())),
        task_tokens: Some(tokens.clone()),
        api_base_url: api_base_url(&base.cfg.server.listen),
        approvals: Some(approvals.clone()),
        settings: fb_engine::Settings::default(),
    }));
    let publisher: Arc<dyn EventPublisher> = bus.clone();
    let worker = Worker::new(engine, publisher, WorkerConfig::default());

    tracing::info!(
        version = fb_config::build_info::VERSION,
        http = %base.cfg.server.listen,
        grpc = %base.cfg.server.grpc_listen,
        role = ?role,
        "starting ForgeBox"
    );

    let mut jobs = tokio::task::JoinSet::new();
    if crate::workbench::enabled(role, &base.cfg.workbench) {
        let executor =
            crate::workbench::executor(&base.store, secret_box.clone(), &base.cfg.workbench);
        let shutdown = shutdown.clone();
        jobs.spawn(async move {
            crate::workbench::run_lines(executor, shutdown).await;
            Ok(())
        });
    }
    if role.runs_worker() {
        let doctor = crate::workbench::doctor(
            &base.store,
            secret_box.clone(),
            &base.cfg.workbench,
            base.registry.clone(),
            crate::workbench::enabled(role, &base.cfg.workbench),
        );
        let shutdown = shutdown.clone();
        jobs.spawn(async move {
            crate::workbench::run_doctor(doctor, shutdown).await;
            Ok(())
        });
    }
    if role.runs_worker() {
        let worker = worker.clone();
        let shutdown = shutdown.clone();
        jobs.spawn(async move {
            worker.run(shutdown).await;
            Ok(())
        });
    }
    if role.runs_gateway() {
        let dispatcher: Option<Arc<dyn TaskDispatcher>> = if role.runs_worker() {
            Some(Arc::new(worker))
        } else {
            None
        };
        let workbench: Option<Arc<dyn fb_gateway::ports::WorkbenchApi>> =
            if crate::workbench::enabled(role, &base.cfg.workbench) {
                let service =
                    crate::workbench::service(&base.store, secret_box.clone(), &base.cfg.workbench)
                        .context("workbench: service not built")?;
                jobs.spawn({
                    let service = service.clone();
                    let shutdown = shutdown.clone();
                    async move {
                        crate::workbench::reconcile_loop(service, shutdown).await;
                        Ok(())
                    }
                });
                Some(service)
            } else {
                None
            };
        let task_tokens: Arc<dyn TaskTokenResolver> = tokens.clone();
        let server = Server::new(
            base.cfg.server.listen.clone(),
            Box::new(bus.subscribe()),
            Deps {
                store: base.store.clone(),
                work: base.store.clone(),
                workbench,
                accounts: Arc::new(StoreAccounts::new(base.store.clone(), base.store.clone())),
                github_apps: base.store.clone(),
                github_connections: base.store.clone(),
                github: Arc::new(
                    fb_github::Client::new(fb_github::API).context("build the GitHub client")?,
                ),
                shared_app: shared_app(env_variable)?,
                registry: base.registry.clone(),
                secret_box: Some(secret_box),
                task_tokens: Some(task_tokens),
                approvals: Some(approvals),
                dispatcher,
                first_password,
                dashboard: dashboard(),
            },
        );
        let shutdown = shutdown.clone();
        jobs.spawn(async move { server.run(shutdown).await.context("server") });
    }

    let mut outcome = Ok(());
    while let Some(joined) = jobs.join_next().await {
        let result = joined.context("join").and_then(|r| r);
        if let Err(err) = result {
            tracing::error!(error = %format!("{err:#}"), "server error");
            shutdown.cancel();
            outcome = Err(err);
        } else {
            shutdown.cancel();
        }
    }

    base.orchestrator.shutdown().await;
    base.registry.shutdown().await;
    fb_telemetry::shutdown();
    base.store.close().await;
    outcome
}

pub async fn run_once(
    config_path: &str,
    prompt: &str,
    provider: Option<String>,
    model: Option<String>,
) -> anyhow::Result<()> {
    let cfg = load(config_path)?;
    let provider = provider.unwrap_or_else(|| first_provider(&cfg));
    let base = open(cfg).await?;
    let shutdown = shutdown_on_signal()?;

    let task = TaskRecord {
        id: uuid::Uuid::new_v4().to_string(),
        status: TaskStatus::Pending,
        prompt: prompt.to_owned(),
        provider,
        model: model.unwrap_or_default(),
        user_id: "cli".to_owned(),
        created_at: chrono::Utc::now(),
        ..TaskRecord::default()
    };
    base.store.create_task(&task).await.context("record task")?;

    let engine = Engine::new(fb_engine::Config {
        worker_id: worker_id(),
        queue: base.store.clone(),
        journal: base.store.clone(),
        registry: base.registry.clone(),
        sandbox: base.orchestrator.clone(),
        permissions: Arc::new(Checker::new(base.cfg.auth.clone(), base.store.clone())),
        task_tokens: None,
        api_base_url: String::new(),
        approvals: None,
        settings: fb_engine::Settings::default(),
    });
    let options = TaskOptions::default();
    let report = tokio::select! {
        r = engine.run_task(&task.id, &options) => r.context("run task"),
        () = shutdown.cancelled() => Err(anyhow::anyhow!("interrupted")),
    };
    base.orchestrator.shutdown().await;
    base.store.close().await;

    let Some(report) = report? else {
        bail!("task {} was not claimable", task.id);
    };
    if report.status != TaskStatus::Completed {
        bail!("task {}: {:?}: {}", task.id, report.status, report.error);
    }
    println!("{}", report.output);
    Ok(())
}

fn first_provider(cfg: &Config) -> String {
    cfg.providers.keys().next().cloned().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_base_url_maps_wildcard_listen_to_loopback() {
        assert_eq!(api_base_url(":8420"), "http://127.0.0.1:8420");
        assert_eq!(api_base_url("10.0.0.1:80"), "http://10.0.0.1:80");
    }

    fn environment(pairs: &[(&str, &str)]) -> impl Fn(&str) -> anyhow::Result<Option<String>> {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        move |name| {
            Ok(pairs
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone()))
        }
    }

    fn pair(app: anyhow::Result<Option<SharedApp>>) -> Option<(String, String)> {
        app.unwrap().map(|app| (app.client_id, app.slug))
    }

    #[rstest::rstest]
    #[case(Ok("v".to_owned()), Ok(Some("v")))]
    #[case(Ok(String::new()), Ok(Some("")))]
    #[case(Err(VarError::NotPresent), Ok(None))]
    #[case(
        Err(VarError::NotUnicode("secret-value".into())),
        Err("FORGEBOX_FIRST_PASSWORD is not valid UTF-8")
    )]
    fn a_variable_is_read_unset_or_refused_by_name(
        #[case] value: Result<String, VarError>,
        #[case] want: Result<Option<&str>, &str>,
    ) {
        let got = variable(FIRST_PASSWORD_VARIABLE, value).map_err(|e| e.to_string());
        assert_eq!(
            got.as_ref().map(Option::as_deref).map_err(String::as_str),
            want
        );
    }

    #[test]
    fn a_shared_app_variable_that_cannot_be_read_stops_the_start() {
        for name in [CLIENT_ID_VARIABLE, APP_SLUG_VARIABLE] {
            let refused = shared_app(|key| {
                if key == name {
                    variable(key, Err(VarError::NotUnicode("x".into())))
                } else {
                    Ok(None)
                }
            })
            .map(|_| ())
            .unwrap_err();
            assert_eq!(refused.to_string(), format!("{name} is not valid UTF-8"));
        }
    }

    #[cfg(all(unix, not(feature = "embed-dashboard")))]
    #[test]
    fn the_dashboard_directory_is_taken_as_given_even_when_not_unicode() {
        use std::os::unix::ffi::OsStringExt as _;
        let raw = std::ffi::OsString::from_vec(b"/srv/d\xffsh".to_vec());
        let cases = [
            (None, std::path::PathBuf::from("web/build")),
            (Some("ui/dist".into()), std::path::PathBuf::from("ui/dist")),
            (Some(raw.clone()), std::path::PathBuf::from(raw)),
        ];
        for (value, want) in cases {
            assert_eq!(dashboard_dir(value.clone()), want, "{value:?}");
        }
    }

    #[test]
    fn the_shared_app_defaults_to_the_one_the_project_registered() {
        assert_eq!(
            pair(shared_app(environment(&[]))),
            Some(("Iv23liFUmF1kIvfFHB28".to_owned(), "forgeboxai".to_owned()))
        );
    }

    #[test]
    fn each_variable_sets_its_own_part_of_the_shared_app() {
        let app = shared_app(environment(&[
            ("FORGEBOX_GITHUB_CLIENT_ID", "Iv23liOwn"),
            ("FORGEBOX_GITHUB_APP_SLUG", "own-app"),
        ]));
        assert_eq!(
            pair(app),
            Some(("Iv23liOwn".to_owned(), "own-app".to_owned()))
        );
        let only_slug = shared_app(environment(&[("FORGEBOX_GITHUB_APP_SLUG", "own-app")]));
        assert_eq!(
            pair(only_slug),
            Some(("Iv23liFUmF1kIvfFHB28".to_owned(), "own-app".to_owned()))
        );
    }

    #[test]
    fn an_empty_value_switches_the_shared_app_off() {
        for name in ["FORGEBOX_GITHUB_CLIENT_ID", "FORGEBOX_GITHUB_APP_SLUG"] {
            assert!(
                shared_app(environment(&[(name, "")])).unwrap().is_none(),
                "{name}"
            );
        }
    }

    #[test]
    fn first_provider_is_deterministic() {
        let mut cfg = Config::defaults();
        assert_eq!(first_provider(&cfg), "");
        cfg.providers.insert("b".into(), Default::default());
        cfg.providers.insert("a".into(), Default::default());
        assert_eq!(first_provider(&cfg), "a");
    }
}
