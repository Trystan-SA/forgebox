use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::error::Elapsed;
use tokio::time::{Instant, MissedTickBehavior, interval_at, timeout};

use crate::state::{AppState, audience_for_token};

pub const AUTH_TIMEOUT: Duration = Duration::from_secs(10);
pub const PING_INTERVAL: Duration = Duration::from_secs(30);
pub const PONG_TIMEOUT: Duration = Duration::from_secs(10);
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
pub const CLOSE_AUTH_ERROR: u16 = 4001;
pub const CLOSE_INTERNAL: u16 = 1011;
const CLOSE_NORMAL: u16 = 1000;
const CLOSE_GOING_AWAY: u16 = 1001;
const CLOSE_REASON_MAX: usize = 123;

#[derive(Debug, thiserror::Error)]
pub(crate) enum WriteError {
    #[error("the client did not take the frame within {after:?}: {source}")]
    Timeout {
        after: Duration,
        #[source]
        source: Elapsed,
    },
    #[error("send the frame: {0}")]
    Socket(#[source] axum::Error),
}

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

#[derive(Debug, Deserialize)]
struct ApprovalPayload {
    #[serde(default)]
    approval_id: String,
    #[serde(default)]
    decision: String,
}

pub(crate) async fn handle(State(state): State<AppState>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| serve(state, socket))
}

async fn serve(state: AppState, mut socket: WebSocket) {
    let audience = match authenticate(&mut socket).await {
        Ok(audience) => audience,
        Err(reason) => {
            tracing::info!(error = %reason, "ws: auth failed");
            refuse(&mut socket, &reason).await;
            return;
        }
    };
    if let Err(err) = write(&mut socket, r#"{"type":"auth_ok"}"#.to_owned()).await {
        tracing::debug!(error = %err, "ws: auth_ok not delivered, the client is gone");
        return;
    }
    let mut client = match state.hub.register(&audience).await {
        Ok(client) => client,
        Err(err) => {
            tracing::warn!(error = %err, "ws: connection not registered");
            close(&mut socket, CLOSE_GOING_AWAY, &err.to_string()).await;
            return;
        }
    };

    let mut ping = interval_at(Instant::now() + PING_INTERVAL, PING_INTERVAL);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last_pong = Instant::now();

    let reason = loop {
        tokio::select! {
            frame = socket.recv() => match frame {
                None | Some(Ok(Message::Close(_))) => break String::new(),
                Some(Err(err)) => {
                    tracing::debug!(error = %err, "ws: read failed, the client is gone");
                    break String::new();
                }
                Some(Ok(Message::Text(text))) => {
                    on_frame(&state, &audience, text.as_bytes(), &mut last_pong).await;
                }
                Some(Ok(Message::Binary(data))) => {
                    on_frame(&state, &audience, &data, &mut last_pong).await;
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            },
            outbound = client.rx.recv() => match outbound {
                None => {
                    tracing::debug!(conn_id = %client.id, "ws: the hub closed this connection");
                    break String::new();
                }
                Some(data) => {
                    if let Err(err) = write(&mut socket, data).await {
                        tracing::debug!(error = %err, "ws: event not delivered, the client is gone");
                        break String::new();
                    }
                }
            },
            _ = ping.tick() => {
                if last_pong.elapsed() > PING_INTERVAL + PONG_TIMEOUT {
                    tracing::debug!("ws: pong timeout");
                    break format!("no pong within {}s of a ping", PONG_TIMEOUT.as_secs());
                }
                if let Err(err) = write(&mut socket, r#"{"type":"ping"}"#.to_owned()).await {
                    tracing::debug!(error = %err, "ws: ping not delivered, the client is gone");
                    break String::new();
                }
            },
        }
    };

    state.hub.unregister(&client).await;
    close(&mut socket, CLOSE_NORMAL, &reason).await;
}

async fn authenticate(socket: &mut WebSocket) -> Result<String, String> {
    let token = first_token(socket).await?;
    let audience = audience_for_token(&token);
    if audience.is_empty() {
        return Err("the auth token is empty".to_owned());
    }
    Ok(audience)
}

async fn refuse(socket: &mut WebSocket, reason: &str) {
    let frame = json!({ "type": "auth_error", "payload": { "error": reason } }).to_string();
    if let Err(err) = write(socket, frame).await {
        tracing::debug!(error = %err, "ws: auth_error not delivered, the client is gone");
    }
    close(socket, CLOSE_AUTH_ERROR, reason).await;
}

pub(crate) async fn first_token(socket: &mut WebSocket) -> Result<String, String> {
    let data = timeout(AUTH_TIMEOUT, async {
        loop {
            match socket.recv().await {
                Some(Ok(Message::Text(text))) => return Ok(text.as_bytes().to_vec()),
                Some(Ok(Message::Binary(data))) => return Ok(data.to_vec()),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Close(_))) | None => {
                    return Err("the connection closed before the auth message".to_owned());
                }
                Some(Err(err)) => return Err(format!("read the auth message: {err}")),
            }
        }
    })
    .await
    .map_err(|elapsed| {
        format!(
            "no auth message within {}s: {elapsed}",
            AUTH_TIMEOUT.as_secs()
        )
    })??;

    let message: Inbound = serde_json::from_slice(&data)
        .map_err(|err| format!("the first message is not a JSON envelope: {err}"))?;
    if message.message_type != "auth" {
        return Err(format!(
            "the first message must be of type auth, not {:?}",
            message.message_type
        ));
    }
    let payload: AuthPayload = serde_json::from_value(message.payload.unwrap_or(Value::Null))
        .map_err(|err| format!("the auth payload must be {{\"token\": \"...\"}}: {err}"))?;
    Ok(payload.token)
}

async fn on_frame(state: &AppState, audience: &str, data: &[u8], last_pong: &mut Instant) {
    let message = match serde_json::from_slice::<Inbound>(data) {
        Ok(message) => message,
        Err(err) => {
            tracing::debug!(error = %err, "ws: frame that is not a JSON envelope ignored");
            return;
        }
    };
    match message.message_type.as_str() {
        "pong" => *last_pong = Instant::now(),
        "tool_approval" => {
            let Some(approvals) = &state.deps.approvals else {
                tracing::debug!("ws: tool_approval ignored, this process has no approvals service");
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
        other => {
            tracing::debug!(message_type = %other, "ws: frame of an unknown type ignored");
        }
    }
}

pub(crate) async fn send(socket: &mut WebSocket, message: Message) -> Result<(), WriteError> {
    match timeout(WRITE_TIMEOUT, socket.send(message)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => Err(WriteError::Socket(err)),
        Err(source) => Err(WriteError::Timeout {
            after: WRITE_TIMEOUT,
            source,
        }),
    }
}

pub(crate) async fn write(socket: &mut WebSocket, data: String) -> Result<(), WriteError> {
    send(socket, Message::Text(data.into())).await
}

pub(crate) fn close_reason(reason: &str) -> &str {
    if reason.len() <= CLOSE_REASON_MAX {
        return reason;
    }
    let mut end = CLOSE_REASON_MAX;
    while !reason.is_char_boundary(end) {
        end -= 1;
    }
    &reason[..end]
}

pub(crate) async fn close(socket: &mut WebSocket, code: u16, reason: &str) {
    let frame = CloseFrame {
        code,
        reason: close_reason(reason).into(),
    };
    if let Err(err) = send(socket, Message::Close(Some(frame))).await {
        tracing::debug!(code, error = %err, "ws: close frame not delivered, the client is gone");
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::short("the auth token is empty", "the auth token is empty")]
    #[case::at_the_limit(&"a".repeat(123), &"a".repeat(123))]
    #[case::over_the_limit(&"a".repeat(130), &"a".repeat(123))]
    #[case::cut_inside_a_character(&format!("{}é", "a".repeat(122)), &"a".repeat(122))]
    fn a_close_reason_fits_the_123_bytes_of_a_close_frame(
        #[case] reason: &str,
        #[case] sent: &str,
    ) {
        assert_eq!(close_reason(reason), sent);
    }
}
