use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::response::Response;
use fb_engine::terminals::{AttachError, Attachment, Output};
use fb_workbench::{State as SessionState, TerminalSize};
use serde_json::Value;
use tokio::sync::broadcast::error::RecvError;

use crate::http::cause;
use crate::state::{AppState, Caller, PEOPLE_ONLY, SIGN_IN_AGAIN};
use crate::ws::{CLOSE_AUTH_ERROR, CLOSE_INTERNAL, close, first_token, send, write};

const CLOSE_NORMAL: u16 = 1000;
const CLOSE_TRY_AGAIN: u16 = 1013;
const CLOSE_UNAVAILABLE: u16 = 4004;

#[derive(Debug, PartialEq, Eq)]
struct Refused {
    code: u16,
    reason: String,
}

impl Refused {
    fn new(code: u16, reason: impl Into<String>) -> Self {
        Self {
            code,
            reason: reason.into(),
        }
    }

    fn internal(what: &str, err: &dyn std::error::Error) -> Self {
        let cause = cause(err);
        tracing::error!(error = %cause, "terminal: {what}");
        Self::new(CLOSE_INTERNAL, format!("{what}: {cause}"))
    }
}

pub(super) async fn handle(
    State(state): State<AppState>,
    Path((id, terminal)): Path<(String, String)>,
    upgrade: WebSocketUpgrade,
) -> Response {
    upgrade.on_upgrade(move |socket| serve(state, id, terminal, socket))
}

async fn user_of(state: &AppState, socket: &mut WebSocket) -> Result<String, Refused> {
    let token = first_token(socket)
        .await
        .map_err(|reason| Refused::new(CLOSE_AUTH_ERROR, reason))?;
    if token.is_empty() {
        return Err(Refused::new(CLOSE_AUTH_ERROR, "the auth token is empty"));
    }
    if token.starts_with(fb_tasktoken::PREFIX) {
        return Err(Refused::new(CLOSE_AUTH_ERROR, PEOPLE_ONLY));
    }
    state
        .deps
        .accounts
        .role(&token)
        .await
        .map_err(|err| Refused::internal("failed to check the caller", &*err))?
        .ok_or_else(|| Refused::new(CLOSE_AUTH_ERROR, SIGN_IN_AGAIN))?;
    let caller = Caller::resolve(
        Some(&format!("Bearer {token}")),
        state.deps.task_tokens.as_ref(),
    )
    .await
    .map_err(|err| {
        let code = if err.status.is_server_error() {
            CLOSE_INTERNAL
        } else {
            CLOSE_AUTH_ERROR
        };
        Refused::new(code, err.message)
    })?;
    Ok(caller.user_id)
}

async fn attachment_of(
    state: &AppState,
    id: &str,
    terminal: &str,
    user: &str,
) -> Result<Attachment, Refused> {
    let unavailable = || {
        Refused::new(
            CLOSE_UNAVAILABLE,
            format!("no ready session {id} on your workbench"),
        )
    };
    let Some(api) = state.deps.workbench.as_ref() else {
        return Err(Refused::new(
            CLOSE_UNAVAILABLE,
            "workbench is not available",
        ));
    };
    let session = api
        .session(id)
        .await
        .map_err(|err| Refused::internal("failed to get the session", &err))?
        .filter(|s| s.state == SessionState::Ready)
        .ok_or_else(unavailable)?;
    let unit = state
        .deps
        .work
        .get_unit(&session.unit_id)
        .await
        .map_err(|err| Refused::internal("failed to get the unit of work", &err))?;
    if !unit.is_some_and(|unit| unit.on_workbench_of(user)) {
        return Err(unavailable());
    }
    api.attach(&session, terminal)
        .await
        .map_err(|err| match err {
            AttachError::NotAvailable => unavailable(),
            AttachError::NoConnection => Refused::new(CLOSE_UNAVAILABLE, err.to_string()),
            other => Refused::internal("failed to attach to the terminal", &other),
        })
}

fn resize_of(text: &str) -> Option<TerminalSize> {
    let message: Value = match serde_json::from_str(text) {
        Ok(message) => message,
        Err(err) => {
            tracing::debug!(error = %err, "terminal: text frame that is not JSON ignored");
            return None;
        }
    };
    if message["type"] != "resize" {
        tracing::debug!(message_type = %message["type"], "terminal: text frame of another type ignored");
        return None;
    }
    let payload = &message["payload"];
    let (Some(cols), Some(rows)) = (payload["cols"].as_u64(), payload["rows"].as_u64()) else {
        tracing::debug!(payload = %payload, "terminal: resize without whole cols and rows ignored");
        return None;
    };
    let size = TerminalSize::parse(cols, rows);
    if size.is_none() {
        tracing::debug!(payload = %payload, "terminal: resize outside 1 to 1000 ignored");
    }
    size
}

async fn serve(state: AppState, id: String, terminal: String, mut socket: WebSocket) {
    let user = match user_of(&state, &mut socket).await {
        Ok(user) => user,
        Err(refused) => {
            tracing::info!(session_id = %id, error = %refused.reason, "terminal: auth failed");
            close(&mut socket, refused.code, &refused.reason).await;
            return;
        }
    };
    let attachment = match attachment_of(&state, &id, &terminal, &user).await {
        Ok(attachment) => attachment,
        Err(refused) => {
            close(&mut socket, refused.code, &refused.reason).await;
            return;
        }
    };
    if let Err(err) = write(&mut socket, r#"{"type":"auth_ok"}"#.to_owned()).await {
        tracing::debug!(session_id = %id, error = %err, "terminal: auth_ok not delivered, the client is gone");
        return;
    }
    let Attachment {
        replay,
        mut output,
        control,
    } = attachment;
    if !replay.is_empty()
        && let Err(err) = send(&mut socket, Message::Binary(replay.into())).await
    {
        tracing::debug!(session_id = %id, error = %err, "terminal: replay not delivered, the client is gone");
        return;
    }
    let (code, reason) = loop {
        tokio::select! {
            frame = socket.recv() => match frame {
                None | Some(Ok(Message::Close(_))) => break (CLOSE_NORMAL, String::new()),
                Some(Err(err)) => {
                    tracing::debug!(session_id = %id, error = %err, "terminal: read failed, the client is gone");
                    break (CLOSE_NORMAL, String::new());
                }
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
                    if let Err(err) = send(&mut socket, Message::Binary(bytes.into())).await {
                        tracing::debug!(session_id = %id, error = %err, "terminal: output not delivered, the client is gone");
                        return;
                    }
                }
                Ok(Output::Exit(code)) => {
                    let frame = format!(r#"{{"type":"exit","payload":{{"code":{code}}}}}"#);
                    if let Err(err) = write(&mut socket, frame).await {
                        tracing::debug!(session_id = %id, error = %err, "terminal: exit not delivered, the client is gone");
                    }
                    break (CLOSE_NORMAL, String::new());
                }
                Err(RecvError::Lagged(skipped)) => {
                    tracing::info!(session_id = %id, skipped, "terminal: the client fell behind the output");
                    break (
                        CLOSE_TRY_AGAIN,
                        format!("the connection fell {skipped} chunks behind the output; reconnect"),
                    );
                }
                Err(RecvError::Closed) => break (CLOSE_NORMAL, String::new()),
            },
        }
    };
    close(&mut socket, code, &reason).await;
}
