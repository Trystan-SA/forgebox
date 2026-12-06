//! `forgebox serve` and `forgebox run`: wiring of the crates.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use fb_brain::{Embedder, MockEmbedder, OpenAiEmbedder};
use fb_config::Config;
use fb_engine::{Approvals, Engine, TaskOptions};
use fb_events::Bus;
use fb_gateway::{
    BrainApi, Dashboard, Deps, EventPublisher, LiveBrain, Server, SharedApp, StoreAccounts,
    TaskDispatcher, TaskTokenResolver, Worker, WorkerConfig,
};
use fb_permissions::Checker;
use fb_plugins::Registry;
use fb_sdk::{BrainStore, TaskRecord, TaskStatus, TaskStore, UserStore};
use fb_storage::PgStore;
use fb_tasktoken::TokenStore;
use fb_vm::Orchestrator;
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

use crate::cli::Role;

/// Period of the maintenance jobs (brain archive purge, token purge). Both
/// are idempotent, so every replica may run them (specs 14.2.6).
const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(60 * 60);
const KEY_FILE_NAME: &str = "encryption.key";
const SHARED_CLIENT_ID: &str = "Iv23liFUmF1kIvfFHB28";
const SHARED_APP_SLUG: &str = "forgeboxai";
const MAINTENANCE_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Subscription buffer of the event bus; 0 selects the bus default.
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

/// Cancelled on SIGINT or SIGTERM.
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

/// `Listen` of the form `:8420` means all interfaces; VMs on the same host
/// reach the gateway through 127.0.0.1.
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

fn embedder(cfg: &Config) -> anyhow::Result<Arc<dyn Embedder>> {
    let provider = if cfg.brain.embedding_provider.is_empty() {
        "openai"
    } else {
        cfg.brain.embedding_provider.as_str()
    };
    let model = if cfg.brain.embedding_model.is_empty() {
        "text-embedding-3-small"
    } else {
        cfg.brain.embedding_model.as_str()
    };
    let api_key = cfg
        .providers
        .get(provider)
        .and_then(|settings| settings.get("api_key"))
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if api_key.is_empty() {
        tracing::warn!("brain: no embedding API key found, using mock embedder");
        return Ok(Arc::new(MockEmbedder::new(1536)));
    }
    let embedder = OpenAiEmbedder::new(api_key, model).context("brain embedder")?;
    tracing::info!(provider, model, "brain embedder configured");
    Ok(Arc::new(embedder))
}

const CLIENT_ID_VARIABLE: &str = "FORGEBOX_GITHUB_CLIENT_ID";
const APP_SLUG_VARIABLE: &str = "FORGEBOX_GITHUB_APP_SLUG";

fn shared_app(lookup: impl Fn(&str) -> Option<String>) -> Option<SharedApp> {
    SharedApp::from_parts(
        &lookup(CLIENT_ID_VARIABLE).unwrap_or_else(|| SHARED_CLIENT_ID.to_owned()),
        &lookup(APP_SLUG_VARIABLE).unwrap_or_else(|| SHARED_APP_SLUG.to_owned()),
    )
}

fn dashboard() -> Option<Dashboard> {
    #[cfg(feature = "embed-dashboard")]
    {
        Some(Dashboard::Embedded)
    }
    #[cfg(not(feature = "embed-dashboard"))]
    {
        let dir =
            std::env::var("FORGEBOX_DASHBOARD_DIR").unwrap_or_else(|_| "web/build".to_owned());
        let found = Dashboard::from_dir(dir);
        if found.is_none() {
            tracing::info!("dashboard not served: no web/build (set FORGEBOX_DASHBOARD_DIR)");
        }
        found
    }
}

/// Hourly: purge archived brain files and expired task tokens.
async fn maintenance(
    shutdown: CancellationToken,
    brain: Arc<fb_brain::Service>,
    tokens: Arc<TokenStore>,
) {
    let mut tick = tokio::time::interval(MAINTENANCE_INTERVAL);
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            _ = tick.tick() => {}
        }
        match tokio::time::timeout(
            MAINTENANCE_TIMEOUT,
            brain.purge_archived(fb_brain::ARCHIVE_RETENTION),
        )
        .await
        {
            Ok(Ok(0)) => {}
            Ok(Ok(purged)) => tracing::info!(purged, "brain archive cleanup"),
            Ok(Err(err)) => tracing::error!(error = %err, "brain archive cleanup failed"),
            Err(_) => tracing::error!("brain archive cleanup timed out"),
        }
        match tokio::time::timeout(MAINTENANCE_TIMEOUT, tokens.purge_expired()).await {
            Ok(Ok(0)) => {}
            Ok(Ok(purged)) => tracing::info!(purged, "task token cleanup"),
            Ok(Err(err)) => tracing::error!(error = %err, "task token cleanup failed"),
            Err(_) => tracing::error!("task token cleanup timed out"),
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

    let first_password = std::env::var("FORGEBOX_FIRST_PASSWORD")
        .ok()
        .filter(|p| !p.is_empty());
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

    let brain_store: Arc<dyn BrainStore> = base.store.clone();
    let brain = Arc::new(fb_brain::Service::new(
        brain_store.clone(),
        embedder(&base.cfg)?,
    ));
    tracing::info!("brain feature enabled");

    // Task tokens and approvals live in PostgreSQL, so any replica accepts
    // a token and any gateway can deliver a decision (specs 14.3.5, 14.3.6).
    let tokens = Arc::new(TokenStore::new(&base.store));
    let approvals = Approvals::new(base.store.clone());
    let bus = Arc::new(
        Bus::start(&base.store, BUS_BUFFER)
            .await
            .context("start event bus")?,
    );

    tokio::spawn(maintenance(shutdown.clone(), brain.clone(), tokens.clone()));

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
                    crate::workbench::service(&base.store, secret_box.clone(), &base.cfg.workbench);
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
        let brain_api: Arc<dyn BrainApi> = Arc::new(LiveBrain::new(brain.clone(), brain_store));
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
                shared_app: shared_app(|name| std::env::var(name).ok()),
                registry: base.registry.clone(),
                brain: Some(brain_api),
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
            // One role ending (a signal) ends the process.
            shutdown.cancel();
        }
    }

    base.orchestrator.shutdown().await;
    base.registry.shutdown().await;
    fb_telemetry::shutdown();
    base.store.close().await;
    outcome
}

/// One-shot task: records it, runs it on this process, prints the result.
/// No gateway runs, so task tokens and approvals are off (Go parity).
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

/// Go picked an arbitrary map entry; the sorted first is deterministic.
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

    fn environment(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        }
    }

    fn pair(app: Option<SharedApp>) -> Option<(String, String)> {
        app.map(|app| (app.client_id, app.slug))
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
            assert!(shared_app(environment(&[(name, "")])).is_none(), "{name}");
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
