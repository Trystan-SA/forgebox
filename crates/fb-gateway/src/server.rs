use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::StatusCode;
use axum::middleware::from_fn;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tower_http::timeout::TimeoutLayer;

use crate::hub::{Hub, HubTask};
use crate::middleware;
use crate::ports::EventSource;
use crate::routes;
use crate::state::{AppState, Deps};

pub const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
pub const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("listen on {addr}: {source}")]
    Bind {
        addr: String,
        #[source]
        source: std::io::Error,
    },
    #[error("http: {0}")]
    Serve(#[source] std::io::Error),
}

pub struct Server {
    listen_addr: String,
    state: AppState,
    hub_task: HubTask,
}

impl Server {
    pub fn new(listen_addr: impl Into<String>, events: Box<dyn EventSource>, deps: Deps) -> Self {
        let (hub, hub_task) = Hub::new(events, 0);
        Self {
            listen_addr: listen_addr.into(),
            state: AppState::new(deps, hub),
            hub_task,
        }
    }

    pub fn into_parts(self) -> (Router, HubTask) {
        (build_router(self.state), self.hub_task)
    }

    pub async fn run(self, shutdown: CancellationToken) -> Result<(), Error> {
        let addr = normalize_listen_addr(&self.listen_addr);
        let listener = TcpListener::bind(&addr)
            .await
            .map_err(|source| Error::Bind {
                addr: addr.clone(),
                source,
            })?;
        tracing::info!(addr = %addr, "HTTP server listening");

        let (router, hub_task) = self.into_parts();
        let hub = tokio::spawn(hub_task.run(shutdown.clone()));

        let serve = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(shutdown.clone().cancelled_owned());
        let mut serve = std::pin::pin!(serve.into_future());

        let outcome = tokio::select! {
            result = &mut serve => result.map_err(Error::Serve),
            () = async {
                shutdown.cancelled().await;
                tokio::time::sleep(SHUTDOWN_GRACE).await;
            } => {
                tracing::error!("HTTP shutdown timed out");
                Ok(())
            }
        };
        shutdown.cancel();
        if let Err(err) = hub.await {
            tracing::error!(error = %err, "hub task");
        }
        tracing::info!("gateway stopped");
        outcome
    }
}

pub fn normalize_listen_addr(addr: &str) -> String {
    if addr.starts_with(':') {
        format!("0.0.0.0{addr}")
    } else {
        addr.to_owned()
    }
}

fn build_router(state: AppState) -> Router {
    routes::api()
        .fallback(middleware::not_found)
        .with_state(state.clone())
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            REQUEST_TIMEOUT,
        ))
        .layer(from_fn(middleware::wrap))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listen_addr_normalisation() {
        let cases = [
            (":8420", "0.0.0.0:8420"),
            ("127.0.0.1:8420", "127.0.0.1:8420"),
            ("localhost:1", "localhost:1"),
        ];
        for (input, want) in cases {
            assert_eq!(normalize_listen_addr(input), want);
        }
    }
}
