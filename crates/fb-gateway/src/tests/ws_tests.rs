use std::time::Duration;

use fb_events::Event;
use futures::{SinkExt, StreamExt};
use rstest::rstest;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

use super::fakes::TestApp;

const WAIT: Duration = Duration::from_secs(5);

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect(app: &TestApp) -> Socket {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app.router.clone();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let (socket, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/ws"))
        .await
        .unwrap();
    socket
}

async fn send_json(socket: &mut Socket, value: serde_json::Value) {
    socket.send(Message::text(value.to_string())).await.unwrap();
}

async fn next_text(socket: &mut Socket) -> String {
    loop {
        match timeout(WAIT, socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
        {
            Message::Text(text) => return text.to_string(),
            Message::Ping(_) | Message::Pong(_) => {}
            other => panic!("unexpected frame: {other:?}"),
        }
    }
}

async fn expect_auth_close(socket: &mut Socket) {
    loop {
        match timeout(WAIT, socket.next()).await.unwrap() {
            Some(Ok(Message::Close(Some(frame)))) => {
                assert_eq!(frame.code, CloseCode::from(4001));
                return;
            }
            Some(Ok(_)) => {}
            other => panic!("expected close 4001, got {other:?}"),
        }
    }
}

async fn authed(app: &TestApp, token: &str) -> Socket {
    let mut socket = connect(app).await;
    send_json(
        &mut socket,
        json!({"type": "auth", "payload": {"token": token}}),
    )
    .await;
    assert_eq!(next_text(&mut socket).await, r#"{"type":"auth_ok"}"#);
    socket
}

#[tokio::test]
async fn authenticated_client_receives_events_for_its_token_only() {
    let app = TestApp::new();
    let mut mine = authed(&app, "alpha").await;
    let mut other = authed(&app, "beta").await;

    app.bus
        .send(Event::new("task.updated", "tok:alpha").with_payload(json!({"id": "t1"})))
        .await
        .unwrap();
    assert_eq!(
        next_text(&mut mine).await,
        r#"{"type":"task.updated","payload":{"id":"t1"}}"#
    );
    app.bus
        .send(Event::new("notification", "tok:beta"))
        .await
        .unwrap();
    assert_eq!(next_text(&mut other).await, r#"{"type":"notification"}"#);
}

#[tokio::test]
async fn first_message_must_be_a_valid_auth() {
    let app = TestApp::new();
    let bad_first = [
        json!({"type": "pong"}),
        json!({"type": "auth", "payload": {"token": ""}}),
        json!({"type": "auth"}),
        json!({"type": "auth", "payload": {"token": 5}}),
    ];
    for first in bad_first {
        let mut socket = connect(&app).await;
        send_json(&mut socket, first.clone()).await;
        expect_auth_close(&mut socket).await;
    }

    let mut socket = connect(&app).await;
    socket.send(Message::text("not json")).await.unwrap();
    expect_auth_close(&mut socket).await;
}

#[rstest]
#[case::not_an_auth(
    json!({"type": "pong"}).to_string(),
    "the first message must be of type auth, not \"pong\""
)]
#[case::empty_token(
    json!({"type": "auth", "payload": {"token": ""}}).to_string(),
    "the auth token is empty"
)]
#[case::no_payload(
    json!({"type": "auth"}).to_string(),
    "the auth payload must be {\"token\": \"...\"}: invalid type: null, expected struct AuthPayload"
)]
#[case::token_not_text(
    json!({"type": "auth", "payload": {"token": 5}}).to_string(),
    "the auth payload must be {\"token\": \"...\"}: invalid type: integer `5`, expected a string"
)]
#[case::not_json(
    "not json".to_owned(),
    "the first message is not a JSON envelope: expected ident at line 1 column 2"
)]
#[tokio::test]
async fn a_refused_handshake_says_why_before_closing_4001(
    #[case] first: String,
    #[case] reason: &str,
) {
    let app = TestApp::new();
    let mut socket = connect(&app).await;
    socket.send(Message::text(first)).await.unwrap();

    let refusal: Value = serde_json::from_str(&next_text(&mut socket).await).unwrap();
    assert_eq!(
        refusal,
        json!({"type": "auth_error", "payload": {"error": reason}})
    );
    match timeout(WAIT, socket.next()).await.unwrap() {
        Some(Ok(Message::Close(Some(frame)))) => {
            assert_eq!(frame.code, CloseCode::from(4001));
            assert_eq!(frame.reason.as_str(), reason);
        }
        other => panic!("expected close 4001, got {other:?}"),
    }
}

#[tokio::test]
async fn garbage_and_pongs_after_auth_are_ignored() {
    let app = TestApp::new();
    let mut socket = authed(&app, "alpha").await;
    socket.send(Message::text("garbage")).await.unwrap();
    send_json(&mut socket, json!({"type": "pong"})).await;
    send_json(&mut socket, json!({"type": "unknown", "payload": 1})).await;
    send_json(
        &mut socket,
        json!({"type": "tool_approval", "payload": {"approval_id": "x", "decision": "approve"}}),
    )
    .await;

    app.bus
        .send(Event::new("ping.me", "tok:alpha"))
        .await
        .unwrap();
    assert_eq!(next_text(&mut socket).await, r#"{"type":"ping.me"}"#);
}
