//! Port of `internal/gateway/ws.go`: `GET /api/v1/ws` (specs 4.0.0).
//!
//! The connection upgrades unauthenticated; the first message must be
//! `{"type":"auth","payload":{"token":"..."}}` within 10 seconds, or the
//! socket is closed with code 4001. After `auth_ok` the client receives the
//! events of its audience (the token is the fan-out key, specs 4.2.2), a
//! `ping` envelope every 30 seconds, and must answer `pong`.
//!
//! # Ownership
//!
//! One task per connection owns the socket and the receiving end of its hub
//! channel and multiplexes reading, writing and the ping timer with
//! `select!`; nothing is shared with other connections.

use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use serde::Deserialize;
use serde_json::Value;
use tokio::time::{Instant, MissedTickBehavior, interval_at, timeout};

use crate::state::{AppState, audience_for_token};

/// Time allowed for the `auth` message.
pub const AUTH_TIMEOUT: Duration = Duration::from_secs(10);
/// Interval of the server `ping` envelope.
pub const PING_INTERVAL: Duration = Duration::from_secs(30);
/// Time allowed for the `pong` after a ping.
pub const PONG_TIMEOUT: Duration = Duration::from_secs(10);
/// Time allowed for one write.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// Close code of a failed handshake.
pub const CLOSE_AUTH_ERROR: u16 = 4001;
/// Normal closure.
const CLOSE_NORMAL: u16 = 1000;

/// What clients send: `{"type": ..., "payload": ...}`.
#[derive(Debug, Deserialize)]
struct Inbound {
    #[serde(default, rename = "type")]
    message_type: String,
    #[serde(default)]
    payload: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct AuthPayload {
    #[serde(default)]
    token: String,
}

/// The body of a `tool_approval` message.
#[derive(Debug, Deserialize)]
struct ApprovalPayload {
    #[serde(default)]
    approval_id: String,
    /// `"approve"` or `"deny"`; anything but `"approve"` denies.
    #[serde(default)]
    decision: String,
}

/// `GET /api/v1/ws`. No origin check, as in Go (`InsecureSkipVerify`): the
/// dev dashboard on :3000 may connect straight to the gateway.
pub(crate) async fn handle(State(state): State<AppState>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| serve(state, socket))
}

async fn serve(state: AppState, mut socket: WebSocket) {
    let audience = match authenticate(&mut socket).await {
        Ok(audience) => audience,
        Err(reason) => {
            tracing::info!(error = %reason, "ws: auth failed");
            close(&mut socket, CLOSE_AUTH_ERROR, "auth failed").await;
            return;
        }
    };
    if write(&mut socket, r#"{"type":"auth_ok"}"#.to_owned())
        .await
        .is_err()
    {
        return;
    }
    let Some(mut client) = state.hub.register(&audience).await else {
        close(&mut socket, 1001, "going away").await;
        return;
    };

    let mut ping = interval_at(Instant::now() + PING_INTERVAL, PING_INTERVAL);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last_pong = Instant::now();

    loop {
        tokio::select! {
            frame = socket.recv() => match frame {
                None | Some(Err(_) | Ok(Message::Close(_))) => break,
                Some(Ok(Message::Text(text))) => {
                    on_frame(&state, &audience, text.as_bytes(), &mut last_pong).await;
                }
                Some(Ok(Message::Binary(data))) => {
                    on_frame(&state, &audience, &data, &mut last_pong).await;
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            },
            outbound = client.rx.recv() => match outbound {
                // The hub dropped us: unregistered, evicted, or stopped.
                None => break,
                Some(data) => {
                    if write(&mut socket, data).await.is_err() {
                        break;
                    }
                }
            },
            _ = ping.tick() => {
                if last_pong.elapsed() > PING_INTERVAL + PONG_TIMEOUT {
                    tracing::debug!("ws: pong timeout");
                    break;
                }
                if write(&mut socket, r#"{"type":"ping"}"#.to_owned()).await.is_err() {
                    break;
                }
            },
        }
    }

    state.hub.unregister(&client).await;
    close(&mut socket, CLOSE_NORMAL, "").await;
}

/// Reads the first message and returns the audience key derived from its
/// token. Any non-empty token is accepted (specs 4.2.2).
async fn authenticate(socket: &mut WebSocket) -> Result<String, String> {
    let token = first_token(socket).await?;
    let audience = audience_for_token(&token);
    if audience.is_empty() {
        return Err("empty token".to_owned());
    }
    Ok(audience)
}

pub(crate) async fn first_token(socket: &mut WebSocket) -> Result<String, String> {
    let data = timeout(AUTH_TIMEOUT, async {
        loop {
            match socket.recv().await {
                Some(Ok(Message::Text(text))) => return Ok(text.as_bytes().to_vec()),
                Some(Ok(Message::Binary(data))) => return Ok(data.to_vec()),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Close(_))) | None => return Err("closed before auth".to_owned()),
                Some(Err(err)) => return Err(err.to_string()),
            }
        }
    })
    .await
    .map_err(|_| "auth timeout".to_owned())??;

    let message: Inbound = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
    if message.message_type != "auth" {
        return Err("first message must be type=auth".to_owned());
    }
    let payload: AuthPayload = serde_json::from_value(message.payload.unwrap_or(Value::Null))
        .map_err(|e| e.to_string())?;
    Ok(payload.token)
}

/// Handles one inbound frame after the handshake: `pong` keeps the
/// connection alive, `tool_approval` answers a human decision, anything
/// else (and any malformed frame) is ignored.
async fn on_frame(state: &AppState, audience: &str, data: &[u8], last_pong: &mut Instant) {
    let Ok(message) = serde_json::from_slice::<Inbound>(data) else {
        return;
    };
    match message.message_type.as_str() {
        "pong" => *last_pong = Instant::now(),
        "tool_approval" => {
            let Some(approvals) = &state.deps.approvals else {
                return;
            };
            let payload = message.payload.unwrap_or(Value::Null);
            let payload: ApprovalPayload = match serde_json::from_value(payload) {
                Ok(p) => p,
                Err(err) => {
                    tracing::info!(error = %err, "ws: bad tool_approval payload");
                    return;
                }
            };
            let approved = payload.decision == "approve";
            match approvals
                .resolve(&payload.approval_id, approved, audience)
                .await
            {
                Ok(true) => {}
                Ok(false) => {
                    tracing::info!(approval_id = %payload.approval_id, "ws: approval already resolved or unknown");
                }
                Err(err) => {
                    tracing::error!(approval_id = %payload.approval_id, error = %err, "ws: resolve approval");
                }
            }
        }
        _ => {}
    }
}

pub(crate) async fn write(socket: &mut WebSocket, data: String) -> Result<(), ()> {
    match timeout(WRITE_TIMEOUT, socket.send(Message::Text(data.into()))).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(()),
    }
}

pub(crate) async fn close(socket: &mut WebSocket, code: u16, reason: &'static str) {
    let frame = CloseFrame {
        code,
        reason: reason.into(),
    };
    let _ = timeout(WRITE_TIMEOUT, socket.send(Message::Close(Some(frame)))).await;
}
