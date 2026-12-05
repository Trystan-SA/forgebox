//! `fb-agent`: the in-VM binary that executes tools inside Firecracker microVMs.
//!
//! Listens on vsock port 10000 (TCP `127.0.0.1:10000` when `/dev/vsock` is absent),
//! serves one request per connection, and shuts down on SIGINT/SIGTERM.

use std::future::Future;
use std::path::Path;
use std::sync::Arc;

use anyhow::Context as _;
use fb_agent::agent::{Agent, Config};
use fb_agent::tools::{CancellationToken, default_registry};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio_vsock::{VMADDR_CID_ANY, VsockAddr, VsockListener};
use tracing::{error, info, warn};

const VSOCK_PORT: u32 = 10000;

enum Listener {
    Vsock(VsockListener),
    Tcp(TcpListener),
}

/// Listens on vsock inside a Firecracker VM; falls back to TCP on localhost for development.
fn listen(port: u32) -> anyhow::Result<Listener> {
    if Path::new("/dev/vsock").exists() {
        let listener = VsockListener::bind(VsockAddr::new(VMADDR_CID_ANY, port))
            .with_context(|| format!("listen on vsock port {port}"))?;
        return Ok(Listener::Vsock(listener));
    }
    let addr = format!("127.0.0.1:{port}");
    warn!(addr = %addr, "vsock not available, falling back to TCP");
    let std_listener =
        std::net::TcpListener::bind(&addr).with_context(|| format!("listen on {addr}"))?;
    std_listener
        .set_nonblocking(true)
        .context("set listener non-blocking")?;
    Ok(Listener::Tcp(
        TcpListener::from_std(std_listener).context("register listener")?,
    ))
}

async fn serve<S, F, Fut>(ctx: CancellationToken, agent: Arc<Agent>, mut accept: F)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    F: FnMut() -> Fut,
    Fut: Future<Output = std::io::Result<S>>,
{
    loop {
        let conn = tokio::select! {
            () = ctx.cancelled() => return,
            conn = accept() => conn,
        };
        match conn {
            Ok(conn) => {
                let agent = Arc::clone(&agent);
                let ctx = ctx.clone();
                tokio::spawn(async move { agent.handle_connection(&ctx, conn).await });
            }
            Err(err) => {
                if ctx.is_cancelled() {
                    return;
                }
                error!(error = %err, "accept error");
            }
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .json()
        .with_writer(std::io::stderr)
        .init();
    info!(pid = std::process::id(), "fb-agent starting");

    let listener = match listen(VSOCK_PORT) {
        Ok(listener) => listener,
        Err(err) => {
            error!(port = VSOCK_PORT, error = %format!("{err:#}"), "failed to listen on vsock");
            std::process::exit(1);
        }
    };

    let ctx = CancellationToken::new();
    let mut sigint = signal(SignalKind::interrupt()).context("install SIGINT handler")?;
    let mut sigterm = signal(SignalKind::terminate()).context("install SIGTERM handler")?;
    let shutdown = ctx.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = sigint.recv() => {}
            _ = sigterm.recv() => {}
        }
        info!("shutting down");
        shutdown.cancel();
    });

    let agent = Arc::new(Agent::new(Config {
        tools: Arc::new(default_registry()),
        workdir: "/workspace".to_string(),
    }));
    info!(vsock_port = VSOCK_PORT, "fb-agent ready");

    match listener {
        Listener::Vsock(l) => {
            serve(ctx, agent, || async {
                l.accept().await.map(|(conn, _)| conn)
            })
            .await;
        }
        Listener::Tcp(l) => {
            serve(ctx, agent, || async {
                l.accept().await.map(|(conn, _)| conn)
            })
            .await;
        }
    }
    Ok(())
}
