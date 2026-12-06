use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::response::Response;
use fb_engine::terminals::{Attachment, Output};
use fb_workbench::{State as SessionState, TerminalSize};
use serde_json::Value;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::timeout;

use crate::state::{ANONYMOUS, AppState, Caller};
use crate::ws::{CLOSE_AUTH_ERROR, WRITE_TIMEOUT, close, first_token, write};

const CLOSE_NORMAL: u16 = 1000;
const CLOSE_TRY_AGAIN: u16 = 1013;
const CLOSE_UNAVAILABLE: u16 = 4004;

pub(super) async fn handle(
    State(state): State<AppState>,
    Path(id): Path<String>,
    upgrade: WebSocketUpgrade,
) -> Response {
    upgrade.on_upgrade(move |socket| serve(state, id, socket))
}

async fn user_of(state: &AppState, socket: &mut WebSocket) -> Option<String> {
    let token = first_token(socket).await.ok().filter(|t| !t.is_empty())?;
    let caller = Caller::resolve(
        Some(&format!("Bearer {token}")),
        state.deps.task_tokens.as_ref(),
    )
    .await
    .ok()?;
    (caller.user_id != ANONYMOUS).then_some(caller.user_id)
}

async fn attachment_of(state: &AppState, id: &str, user: &str) -> Option<Attachment> {
    let api = state.deps.workbench.as_ref()?;
    let session = api
        .session(id)
        .await
        .ok()
        .flatten()
        .filter(|s| s.state == SessionState::Ready)?;
    let unit = state.deps.work.get_unit(&session.unit_id).await.ok()??;
    if !unit.on_workbench_of(user) {
        return None;
    }
    api.attach(&session).await.ok()
}

async fn send_binary(socket: &mut WebSocket, bytes: Vec<u8>) -> Result<(), ()> {
    match timeout(WRITE_TIMEOUT, socket.send(Message::Binary(bytes.into()))).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(()),
    }
}

fn resize_of(text: &str) -> Option<TerminalSize> {
    let message: Value = serde_json::from_str(text).ok()?;
    if message["type"] != "resize" {
        return None;
    }
    TerminalSize::parse(
        message["payload"]["cols"].as_u64()?,
        message["payload"]["rows"].as_u64()?,
    )
}

async fn serve(state: AppState, id: String, mut socket: WebSocket) {
    let Some(user) = user_of(&state, &mut socket).await else {
        close(&mut socket, CLOSE_AUTH_ERROR, "auth failed").await;
        return;
    };
    let Some(attachment) = attachment_of(&state, &id, &user).await else {
        close(&mut socket, CLOSE_UNAVAILABLE, "terminal not available").await;
        return;
    };
    if write(&mut socket, r#"{"type":"auth_ok"}"#.to_owned())
        .await
        .is_err()
    {
        return;
    }
    let Attachment {
        replay,
        mut output,
        control,
    } = attachment;
    if !replay.is_empty() && send_binary(&mut socket, replay).await.is_err() {
        return;
    }
    let code = loop {
        tokio::select! {
            frame = socket.recv() => match frame {
                None | Some(Err(_) | Ok(Message::Close(_))) => break CLOSE_NORMAL,
                Some(Ok(Message::Binary(bytes))) => control.input(bytes.to_vec()).await,
                Some(Ok(Message::Text(text))) => {
                    if let Some(size) = resize_of(text.as_str()) {
                        control.resize(size).await;
                    }
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            },
            produced = output.recv() => match produced {
                Ok(Output::Data(bytes)) => {
                    if send_binary(&mut socket, bytes).await.is_err() {
                        return;
                    }
                }
                Ok(Output::Exit(code)) => {
                    let frame = format!(r#"{{"type":"exit","payload":{{"code":{code}}}}}"#);
                    let _ = write(&mut socket, frame).await;
                    break CLOSE_NORMAL;
                }
                Err(RecvError::Lagged(_)) => break CLOSE_TRY_AGAIN,
                Err(RecvError::Closed) => break CLOSE_NORMAL,
            },
        }
    };
    close(&mut socket, code, "").await;
}
