use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use fb_agent::tools::Registry;
use serde_json::Value;
use tracing::{debug, error, info, warn};

use crate::{
    AllocRequest, Backend, Error, ExecResult, FirecrackerBackend, FirecrackerConfig, Handle,
    HostBackend, Mode,
};

#[derive(Clone, Default)]
pub struct Config {
    pub backend: Option<Arc<dyn Backend>>,
    pub mode: Mode,
    pub pool_size: usize,
    pub kernel_path: Option<PathBuf>,
    pub rootfs_path: Option<PathBuf>,
    pub default_memory_mb: Option<u32>,
    pub default_vcpus: Option<u32>,
    pub default_timeout: Option<Duration>,
    pub tools: Option<Arc<Registry>>,
}

#[derive(Clone)]
pub struct Pool {
    inner: Arc<Inner>,
}

struct Inner {
    config: Config,
    backend: Arc<dyn Backend>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    warm: Vec<Handle>,
    booting: usize,
    closed: bool,
    active: HashMap<String, Allocation>,
}

struct Allocation {
    handle: Handle,
    timeout: Option<Duration>,
}

fn select_backend(config: &Config) -> Result<Arc<dyn Backend>, Error> {
    if let Some(backend) = &config.backend {
        return Ok(Arc::clone(backend));
    }
    match config.mode {
        Mode::Host => {
            let tools = config.tools.clone().ok_or(Error::ToolsRequired)?;
            warn!("host backend: tools run in this process with no isolation");
            Ok(Arc::new(HostBackend::new(tools)))
        }
        Mode::Firecracker => {
            let defaults = FirecrackerConfig::default();
            Ok(Arc::new(FirecrackerBackend::new(FirecrackerConfig {
                kernel_path: config.kernel_path.clone(),
                rootfs_path: config.rootfs_path.clone(),
                default_memory_mb: config
                    .default_memory_mb
                    .unwrap_or(defaults.default_memory_mb),
                default_vcpus: config.default_vcpus.unwrap_or(defaults.default_vcpus),
                ..defaults
            })))
        }
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn warm_request(&self) -> AllocRequest {
        AllocRequest {
            memory_mb: self.config.default_memory_mb,
            vcpus: self.config.default_vcpus,
            ..AllocRequest::default()
        }
    }

    fn fits_warm(&self, request: &AllocRequest) -> bool {
        let warm = self.warm_request();
        request.env.is_empty()
            && !request.network_access
            && !request.control_plane_access
            && request.memory_mb == warm.memory_mb
            && request.vcpus == warm.vcpus
    }

    async fn discard(&self, handle: &Handle) {
        if let Err(err) = self.backend.destroy(handle).await {
            error!(id = handle.id(), backend = self.backend.name(), error = %err, "destroy of a sandbox booted after shutdown failed");
        }
    }

    async fn replenish(&self) {
        let needed = {
            let mut state = self.lock();
            if state.closed {
                return;
            }
            let needed = self
                .config
                .pool_size
                .saturating_sub(state.warm.len() + state.booting);
            state.booting += needed;
            needed
        };
        for done in 0..needed {
            let booted = self.backend.boot(&self.warm_request()).await;
            let late = {
                let mut state = self.lock();
                match booted {
                    Ok(handle) if state.closed => {
                        state.booting = state.booting.saturating_sub(needed - done);
                        Some(handle)
                    }
                    Ok(handle) => {
                        state.booting = state.booting.saturating_sub(1);
                        state.warm.push(handle);
                        None
                    }
                    Err(err) => {
                        state.booting = state.booting.saturating_sub(needed - done);
                        warn!(backend = self.backend.name(), error = %err, "warm pool replenish failed");
                        return;
                    }
                }
            };
            if let Some(handle) = late {
                self.discard(&handle).await;
                return;
            }
        }
    }
}

impl Pool {
    pub async fn new(config: Config) -> Result<Self, Error> {
        let backend = select_backend(&config)?;
        let inner = Arc::new(Inner {
            config,
            backend,
            state: Mutex::new(State::default()),
        });
        info!(
            backend = inner.backend.name(),
            warm_pool_size = inner.config.pool_size,
            "pool starting"
        );
        for index in 0..inner.config.pool_size {
            match inner.backend.boot(&inner.warm_request()).await {
                Ok(handle) => inner.lock().warm.push(handle),
                Err(err) => {
                    warn!(index, backend = inner.backend.name(), error = %err, "warm pool pre-boot failed");
                }
            }
        }
        if inner.config.pool_size > 0 {
            info!(
                available = inner.lock().warm.len(),
                requested = inner.config.pool_size,
                "warm pool ready"
            );
        }
        Ok(Self { inner })
    }

    pub async fn allocate(&self, request: AllocRequest) -> Result<String, Error> {
        let request = AllocRequest {
            memory_mb: request.memory_mb.or(self.inner.config.default_memory_mb),
            vcpus: request.vcpus.or(self.inner.config.default_vcpus),
            timeout: request.timeout.or(self.inner.config.default_timeout),
            ..request
        };
        let timeout = request.timeout;
        let warm = {
            let mut state = self.inner.lock();
            if state.closed {
                return Err(Error::Closed);
            }
            if self.inner.fits_warm(&request) {
                state.warm.pop()
            } else {
                None
            }
        };
        if let Some(handle) = warm {
            let id = handle.id().to_owned();
            self.inner
                .lock()
                .active
                .insert(id.clone(), Allocation { handle, timeout });
            let inner = Arc::clone(&self.inner);
            tokio::spawn(async move { inner.replenish().await });
            debug!(id = %id, backend = self.inner.backend.name(), "sandbox allocated from the warm pool");
            return Ok(id);
        }
        let handle = self.inner.backend.boot(&request).await?;
        let id = handle.id().to_owned();
        let late = {
            let mut state = self.inner.lock();
            if state.closed {
                Some(handle)
            } else {
                state
                    .active
                    .insert(id.clone(), Allocation { handle, timeout });
                None
            }
        };
        if let Some(handle) = late {
            self.inner.discard(&handle).await;
            return Err(Error::Closed);
        }
        debug!(id = %id, backend = self.inner.backend.name(), "sandbox allocated by a fresh boot");
        Ok(id)
    }

    pub async fn execute(&self, id: &str, tool: &str, input: &Value) -> Result<ExecResult, Error> {
        let (handle, timeout) = {
            let state = self.inner.lock();
            let allocation = state
                .active
                .get(id)
                .ok_or_else(|| Error::NotFound(id.to_owned()))?;
            (allocation.handle.clone(), allocation.timeout)
        };
        let start = Instant::now();
        let mut result = self
            .inner
            .backend
            .exec(&handle, tool, input, timeout)
            .await?;
        if result.duration_ms == 0 {
            result.duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        }
        Ok(result)
    }

    pub async fn release(&self, id: &str) {
        let allocation = self.inner.lock().active.remove(id);
        let Some(allocation) = allocation else {
            return;
        };
        if let Err(err) = self.inner.backend.destroy(&allocation.handle).await {
            error!(id, backend = self.inner.backend.name(), error = %err, "sandbox destroy failed");
        }
        debug!(id, backend = self.inner.backend.name(), "sandbox released");
    }

    pub async fn shutdown(&self) {
        let (active, warm) = {
            let mut state = self.inner.lock();
            state.closed = true;
            (
                std::mem::take(&mut state.active),
                std::mem::take(&mut state.warm),
            )
        };
        let handles = active
            .into_values()
            .map(|allocation| allocation.handle)
            .chain(warm);
        for handle in handles {
            if let Err(err) = self.inner.backend.destroy(&handle).await {
                error!(id = handle.id(), backend = self.inner.backend.name(), error = %err, "shutdown: destroy failed");
            }
        }
        info!(backend = self.inner.backend.name(), "pool shut down");
    }

    #[must_use]
    pub fn status(&self) -> (usize, usize) {
        let state = self.inner.lock();
        (state.warm.len(), state.active.len())
    }

    #[must_use]
    pub fn default_timeout(&self) -> Option<Duration> {
        self.inner.config.default_timeout
    }

    #[must_use]
    pub fn backend(&self) -> &Arc<dyn Backend> {
        &self.inner.backend
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use async_trait::async_trait;
    use fb_agent::tools::{CancellationToken, Tool, ToolError, ToolResult};
    use rstest::rstest;
    use serde_json::json;

    use super::*;
    use crate::MockBackend;

    struct Echo;

    #[async_trait]
    impl Tool for Echo {
        fn name(&self) -> &str {
            "echo"
        }

        async fn execute(
            &self,
            _ctx: &CancellationToken,
            input: &[u8],
        ) -> Result<ToolResult, ToolError> {
            Ok(ToolResult::ok(String::from_utf8_lossy(input)))
        }
    }

    fn tools() -> Arc<Registry> {
        let mut registry = Registry::new();
        registry.register(Arc::new(Echo));
        Arc::new(registry)
    }

    async fn host_pool() -> Pool {
        Pool::new(Config {
            tools: Some(tools()),
            default_timeout: Some(Duration::from_secs(5)),
            ..Config::default()
        })
        .await
        .unwrap()
    }

    fn counting_backend(
        boots: Arc<AtomicUsize>,
        destroyed: Arc<Mutex<Vec<String>>>,
    ) -> MockBackend {
        let mut backend = MockBackend::new();
        backend.expect_name().return_const("mock");
        backend.expect_boot().returning(move |_| {
            let n = boots.fetch_add(1, Ordering::SeqCst);
            Ok(Handle::new(format!("vm-{n}"), ()))
        });
        backend.expect_destroy().returning(move |handle| {
            destroyed.lock().unwrap().push(handle.id().to_owned());
            Ok(())
        });
        backend
    }

    async fn settled(pool: &Pool, warm: usize) {
        for _ in 0..200 {
            if pool.status().0 == warm {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the warm pool holds {} instead of {warm}", pool.status().0);
    }

    #[tokio::test]
    async fn a_host_sandbox_is_allocated_used_and_released() {
        let pool = host_pool().await;
        let id = pool.allocate(AllocRequest::default()).await.unwrap();
        let result = pool.execute(&id, "echo", &json!("hi")).await.unwrap();
        assert!(!result.is_error);
        assert_eq!(result.content, r#""hi""#);
        pool.release(&id).await;
        let err = pool.execute(&id, "echo", &Value::Null).await.unwrap_err();
        assert!(matches!(err, Error::NotFound(found) if found == id));
    }

    #[tokio::test]
    async fn a_host_pool_without_tools_cannot_be_built() {
        let err = Pool::new(Config::default()).await.err().unwrap();
        assert!(matches!(err, Error::ToolsRequired));
    }

    #[tokio::test]
    async fn the_default_mode_is_host() {
        let pool = Pool::new(Config {
            tools: Some(tools()),
            ..Config::default()
        })
        .await
        .unwrap();
        assert_eq!(pool.backend().name(), "host");
    }

    #[tokio::test]
    async fn the_firecracker_mode_builds_the_firecracker_backend() {
        let pool = Pool::new(Config {
            mode: Mode::Firecracker,
            ..Config::default()
        })
        .await
        .unwrap();
        assert_eq!(pool.backend().name(), "firecracker");
        let err = pool.allocate(AllocRequest::default()).await.unwrap_err();
        assert!(matches!(err, Error::MissingFields(_)), "{err:?}");
    }

    #[tokio::test]
    async fn a_callers_backend_wins_over_the_mode() {
        let mut backend = MockBackend::new();
        backend.expect_name().return_const("mine");
        let pool = Pool::new(Config {
            backend: Some(Arc::new(backend)),
            mode: Mode::Firecracker,
            ..Config::default()
        })
        .await
        .unwrap();
        assert_eq!(pool.backend().name(), "mine");
    }

    #[tokio::test]
    async fn the_status_counts_the_active_sandboxes() {
        let pool = host_pool().await;
        assert_eq!(pool.status(), (0, 0));
        let id = pool.allocate(AllocRequest::default()).await.unwrap();
        assert_eq!(pool.status(), (0, 1));
        pool.release(&id).await;
        assert_eq!(pool.status(), (0, 0));
    }

    #[tokio::test]
    async fn releasing_twice_or_an_unknown_id_is_harmless() {
        let pool = host_pool().await;
        let id = pool.allocate(AllocRequest::default()).await.unwrap();
        pool.release(&id).await;
        pool.release(&id).await;
        pool.release("nope").await;
    }

    #[tokio::test]
    async fn a_tool_error_is_reported_as_content() {
        struct Boom;

        #[async_trait]
        impl Tool for Boom {
            fn name(&self) -> &str {
                "boom"
            }

            async fn execute(
                &self,
                _ctx: &CancellationToken,
                input: &[u8],
            ) -> Result<ToolResult, ToolError> {
                serde_json::from_slice::<Value>(input).map_err(ToolError::InvalidInput)?;
                Err(ToolError::InvalidInput(
                    serde_json::from_str::<Value>("{").unwrap_err(),
                ))
            }
        }

        let mut registry = Registry::new();
        registry.register(Arc::new(Boom));
        let pool = Pool::new(Config {
            tools: Some(Arc::new(registry)),
            ..Config::default()
        })
        .await
        .unwrap();
        let id = pool.allocate(AllocRequest::default()).await.unwrap();
        let result = pool.execute(&id, "boom", &Value::Null).await.unwrap();
        assert!(result.is_error);
        assert!(result.content.contains("tool error"), "{}", result.content);
    }

    #[tokio::test]
    async fn the_pool_boots_its_warm_sandboxes_with_the_default_size() {
        let boots = Arc::new(AtomicUsize::new(0));
        let mut backend = MockBackend::new();
        backend.expect_name().return_const("mock");
        let counter = Arc::clone(&boots);
        backend
            .expect_boot()
            .withf(|request| request.memory_mb == Some(512) && request.vcpus == Some(2))
            .returning(move |_| {
                let n = counter.fetch_add(1, Ordering::SeqCst);
                Ok(Handle::new(format!("vm-{n}"), ()))
            });
        let pool = Pool::new(Config {
            backend: Some(Arc::new(backend)),
            pool_size: 3,
            default_memory_mb: Some(512),
            default_vcpus: Some(2),
            ..Config::default()
        })
        .await
        .unwrap();
        assert_eq!(boots.load(Ordering::SeqCst), 3);
        assert_eq!(pool.status(), (3, 0));
    }

    #[tokio::test]
    async fn an_allocation_takes_a_warm_sandbox_and_the_pool_boots_a_replacement() {
        let boots = Arc::new(AtomicUsize::new(0));
        let destroyed = Arc::default();
        let pool = Pool::new(Config {
            backend: Some(Arc::new(counting_backend(Arc::clone(&boots), destroyed))),
            pool_size: 2,
            ..Config::default()
        })
        .await
        .unwrap();
        let id = pool.allocate(AllocRequest::default()).await.unwrap();
        assert!(id.starts_with("vm-"));
        settled(&pool, 2).await;
        assert_eq!(pool.status(), (2, 1));
        assert_eq!(boots.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn several_allocations_at_once_do_not_overfill_the_warm_pool() {
        let boots = Arc::new(AtomicUsize::new(0));
        let pool = Pool::new(Config {
            backend: Some(Arc::new(counting_backend(
                Arc::clone(&boots),
                Arc::default(),
            ))),
            pool_size: 4,
            ..Config::default()
        })
        .await
        .unwrap();
        for _ in 0..4 {
            pool.allocate(AllocRequest::default()).await.unwrap();
        }
        settled(&pool, 4).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(pool.status(), (4, 4));
        assert_eq!(boots.load(Ordering::SeqCst), 8);
    }

    #[tokio::test]
    async fn without_a_warm_sandbox_an_allocation_boots_a_fresh_one_with_the_defaults() {
        let mut backend = MockBackend::new();
        backend.expect_name().return_const("mock");
        backend
            .expect_boot()
            .withf(|request| {
                request.memory_mb == Some(64)
                    && request.vcpus == Some(4)
                    && request.timeout == Some(Duration::from_secs(9))
            })
            .times(1)
            .returning(|_| Ok(Handle::new("vm-x", ())));
        let pool = Pool::new(Config {
            backend: Some(Arc::new(backend)),
            default_memory_mb: Some(64),
            default_vcpus: Some(4),
            default_timeout: Some(Duration::from_secs(9)),
            ..Config::default()
        })
        .await
        .unwrap();
        assert_eq!(
            pool.allocate(AllocRequest::default()).await.unwrap(),
            "vm-x"
        );
    }

    #[tokio::test]
    async fn what_the_request_gives_wins_over_the_defaults() {
        let mut backend = MockBackend::new();
        backend.expect_name().return_const("mock");
        backend
            .expect_boot()
            .withf(|request| request.memory_mb == Some(1024))
            .returning(|_| Ok(Handle::new("vm-x", ())));
        let pool = Pool::new(Config {
            backend: Some(Arc::new(backend)),
            default_memory_mb: Some(64),
            ..Config::default()
        })
        .await
        .unwrap();
        pool.allocate(AllocRequest {
            memory_mb: Some(1024),
            ..AllocRequest::default()
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_boot_failure_on_allocation_is_returned() {
        let mut backend = MockBackend::new();
        backend.expect_name().return_const("mock");
        backend
            .expect_boot()
            .returning(|_| Err(Error::Boot("no kvm".into())));
        let pool = Pool::new(Config {
            backend: Some(Arc::new(backend)),
            ..Config::default()
        })
        .await
        .unwrap();
        let err = pool.allocate(AllocRequest::default()).await.unwrap_err();
        assert!(matches!(err, Error::Boot(message) if message == "no kvm"));
        assert_eq!(pool.status(), (0, 0));
    }

    #[tokio::test]
    async fn a_failed_pre_boot_is_skipped_and_the_pool_is_smaller() {
        let boots = Arc::new(AtomicUsize::new(0));
        let mut backend = MockBackend::new();
        backend.expect_name().return_const("mock");
        let counter = Arc::clone(&boots);
        backend.expect_boot().returning(move |_| {
            let n = counter.fetch_add(1, Ordering::SeqCst);
            if n == 1 {
                Err(Error::Boot("flaky".into()))
            } else {
                Ok(Handle::new(format!("vm-{n}"), ()))
            }
        });
        let pool = Pool::new(Config {
            backend: Some(Arc::new(backend)),
            pool_size: 3,
            ..Config::default()
        })
        .await
        .unwrap();
        assert_eq!(pool.status(), (2, 0));
    }

    #[tokio::test]
    async fn the_request_timeout_is_passed_to_the_backend_and_the_duration_is_measured() {
        let mut backend = MockBackend::new();
        backend.expect_name().return_const("mock");
        backend
            .expect_boot()
            .returning(|_| Ok(Handle::new("vm-x", ())));
        backend
            .expect_exec()
            .withf(|_, tool, _, timeout| tool == "t" && *timeout == Some(Duration::from_secs(7)))
            .returning(|_, _, _, _| {
                std::thread::sleep(Duration::from_millis(5));
                Ok(ExecResult::ok("done"))
            });
        let pool = Pool::new(Config {
            backend: Some(Arc::new(backend)),
            ..Config::default()
        })
        .await
        .unwrap();
        let id = pool
            .allocate(AllocRequest {
                timeout: Some(Duration::from_secs(7)),
                ..AllocRequest::default()
            })
            .await
            .unwrap();
        let result = pool.execute(&id, "t", &Value::Null).await.unwrap();
        assert!(result.duration_ms >= 1, "{}", result.duration_ms);
    }

    struct Scripted {
        boots: AtomicUsize,
        outcomes: Vec<(Duration, bool)>,
    }

    #[async_trait]
    impl Backend for Scripted {
        fn name(&self) -> &'static str {
            "scripted"
        }

        async fn boot(&self, _request: &AllocRequest) -> Result<Handle, Error> {
            let n = self.boots.fetch_add(1, Ordering::SeqCst);
            let (delay, ok) = self
                .outcomes
                .get(n)
                .copied()
                .unwrap_or((Duration::ZERO, true));
            tokio::time::sleep(delay).await;
            if ok {
                Ok(Handle::new(format!("vm-{n}"), ()))
            } else {
                Err(Error::Boot("flaky".into()))
            }
        }

        async fn exec(
            &self,
            _handle: &Handle,
            _tool: &str,
            _input: &Value,
            _timeout: Option<Duration>,
        ) -> Result<ExecResult, Error> {
            Ok(ExecResult::ok(""))
        }

        async fn destroy(&self, _handle: &Handle) -> Result<(), Error> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_failed_replacement_does_not_wipe_the_count_of_the_boots_still_under_way() {
        let backend = Scripted {
            boots: AtomicUsize::new(0),
            outcomes: vec![
                (Duration::ZERO, true),
                (Duration::ZERO, true),
                (Duration::from_millis(60), false),
                (Duration::from_millis(120), true),
            ],
        };
        let pool = Pool::new(Config {
            backend: Some(Arc::new(backend)),
            pool_size: 2,
            ..Config::default()
        })
        .await
        .unwrap();
        pool.allocate(AllocRequest::default()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        pool.allocate(AllocRequest::default()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(pool.inner.lock().booting, 0);
        pool.allocate(AllocRequest::default()).await.unwrap();
        settled(&pool, 2).await;
    }

    #[rstest]
    #[case(AllocRequest { env: [("A".to_owned(), "b".to_owned())].into(), ..AllocRequest::default() })]
    #[case(AllocRequest { memory_mb: Some(2048), ..AllocRequest::default() })]
    #[case(AllocRequest { vcpus: Some(8), ..AllocRequest::default() })]
    #[case(AllocRequest { network_access: true, ..AllocRequest::default() })]
    #[case(AllocRequest { control_plane_access: true, ..AllocRequest::default() })]
    #[tokio::test]
    async fn a_request_that_differs_from_the_warm_ones_gets_a_fresh_boot(
        #[case] request: AllocRequest,
    ) {
        let boots = Arc::new(AtomicUsize::new(0));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut backend = MockBackend::new();
        backend.expect_name().return_const("mock");
        let counter = Arc::clone(&boots);
        let sink = Arc::clone(&seen);
        backend.expect_boot().returning(move |request| {
            sink.lock().unwrap().push(request.clone());
            let n = counter.fetch_add(1, Ordering::SeqCst);
            Ok(Handle::new(format!("vm-{n}"), ()))
        });
        let pool = Pool::new(Config {
            backend: Some(Arc::new(backend)),
            pool_size: 1,
            default_memory_mb: Some(512),
            default_vcpus: Some(2),
            ..Config::default()
        })
        .await
        .unwrap();
        let id = pool.allocate(request.clone()).await.unwrap();
        assert_eq!(id, "vm-1");
        assert_eq!(pool.status(), (1, 1));
        let last = seen.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last.env, request.env);
        assert_eq!(last.network_access, request.network_access);
    }

    #[tokio::test]
    async fn a_request_that_asks_the_defaults_takes_a_warm_sandbox() {
        let boots = Arc::new(AtomicUsize::new(0));
        let pool = Pool::new(Config {
            backend: Some(Arc::new(counting_backend(
                Arc::clone(&boots),
                Arc::default(),
            ))),
            pool_size: 1,
            default_memory_mb: Some(512),
            default_vcpus: Some(2),
            ..Config::default()
        })
        .await
        .unwrap();
        let id = pool
            .allocate(AllocRequest {
                memory_mb: Some(512),
                vcpus: Some(2),
                ..AllocRequest::default()
            })
            .await
            .unwrap();
        assert_eq!(id, "vm-0");
    }

    #[tokio::test]
    async fn a_destroy_failure_on_release_is_logged_not_returned() {
        let mut backend = MockBackend::new();
        backend.expect_name().return_const("mock");
        backend
            .expect_boot()
            .returning(|_| Ok(Handle::new("vm-x", ())));
        backend
            .expect_destroy()
            .times(1)
            .returning(|_| Err(Error::Boot("stuck".into())));
        let pool = Pool::new(Config {
            backend: Some(Arc::new(backend)),
            ..Config::default()
        })
        .await
        .unwrap();
        let id = pool.allocate(AllocRequest::default()).await.unwrap();
        pool.release(&id).await;
        assert_eq!(pool.status(), (0, 0));
    }

    #[rstest]
    #[case(0, 0)]
    #[case(2, 0)]
    #[case(0, 3)]
    #[case(2, 3)]
    #[tokio::test]
    async fn a_shutdown_destroys_every_active_and_warm_sandbox(
        #[case] warm: usize,
        #[case] active: usize,
    ) {
        let boots = Arc::new(AtomicUsize::new(0));
        let destroyed = Arc::new(Mutex::new(Vec::new()));
        let pool = Pool::new(Config {
            backend: Some(Arc::new(counting_backend(boots, Arc::clone(&destroyed)))),
            pool_size: warm,
            ..Config::default()
        })
        .await
        .unwrap();
        let mut fresh = Vec::new();
        for _ in 0..active {
            fresh.push(pool.allocate(AllocRequest::default()).await.unwrap());
        }
        settled(&pool, warm).await;
        let alive = pool.status().0 + pool.status().1;
        pool.shutdown().await;
        assert_eq!(pool.status(), (0, 0));
        assert_eq!(destroyed.lock().unwrap().len(), alive);
    }

    struct Slow {
        boots: AtomicUsize,
        destroyed: Arc<Mutex<Vec<String>>>,
    }

    #[async_trait]
    impl Backend for Slow {
        fn name(&self) -> &'static str {
            "slow"
        }

        async fn boot(&self, _request: &AllocRequest) -> Result<Handle, Error> {
            let n = self.boots.fetch_add(1, Ordering::SeqCst);
            if n > 0 {
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
            Ok(Handle::new(format!("vm-{n}"), ()))
        }

        async fn exec(
            &self,
            _handle: &Handle,
            _tool: &str,
            _input: &Value,
            _timeout: Option<Duration>,
        ) -> Result<ExecResult, Error> {
            Ok(ExecResult::ok(""))
        }

        async fn destroy(&self, handle: &Handle) -> Result<(), Error> {
            self.destroyed.lock().unwrap().push(handle.id().to_owned());
            Ok(())
        }
    }

    async fn slow_pool() -> (Pool, Arc<Mutex<Vec<String>>>) {
        let destroyed = Arc::new(Mutex::new(Vec::new()));
        let pool = Pool::new(Config {
            backend: Some(Arc::new(Slow {
                boots: AtomicUsize::new(0),
                destroyed: Arc::clone(&destroyed),
            })),
            pool_size: 1,
            ..Config::default()
        })
        .await
        .unwrap();
        (pool, destroyed)
    }

    #[tokio::test]
    async fn a_replacement_that_finishes_booting_after_shutdown_is_destroyed() {
        let (pool, destroyed) = slow_pool().await;
        pool.allocate(AllocRequest::default()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        pool.shutdown().await;
        tokio::time::sleep(Duration::from_millis(250)).await;
        let mut ids = destroyed.lock().unwrap().clone();
        ids.sort();
        assert_eq!(ids, ["vm-0", "vm-1"]);
        assert_eq!(pool.status(), (0, 0));
    }

    #[tokio::test]
    async fn a_pool_that_was_shut_down_allocates_nothing() {
        let (pool, destroyed) = slow_pool().await;
        pool.shutdown().await;
        let refused = pool.allocate(AllocRequest::default()).await;
        assert!(matches!(refused, Err(Error::Closed)), "{refused:?}");
        assert_eq!(pool.status(), (0, 0));
        assert_eq!(destroyed.lock().unwrap().len(), 1);
    }
}
