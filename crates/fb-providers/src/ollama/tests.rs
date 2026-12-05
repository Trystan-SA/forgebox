use fb_sdk::{CompletionRequest, Message, Plugin, ProviderPlugin, StreamEventType, ToolDef};
use futures::StreamExt;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;

async fn init(cfg: Value) -> Provider {
    let p = Provider::new();
    p.init(cfg.as_object().cloned().unwrap()).await.unwrap();
    p
}

fn req() -> CompletionRequest {
    CompletionRequest {
        system_prompt: "be brief".into(),
        messages: vec![
            Message {
                role: "user".into(),
                content: "hi".into(),
                ..Default::default()
            },
            Message {
                role: "assistant".into(),
                content: "hello".into(),
                ..Default::default()
            },
        ],
        tools: vec![ToolDef {
            name: "ignored".into(),
            ..Default::default()
        }],
        max_tokens: 99,
        ..Default::default()
    }
}

#[tokio::test]
async fn init_defaults_and_overrides() {
    let p = Provider::new();
    assert!(p.state().is_err());
    p.init(Map::new()).await.unwrap();
    assert_eq!(p.state().unwrap().base_url, "http://localhost:11434");
    p.init(json!({"base_url": ""}).as_object().cloned().unwrap())
        .await
        .unwrap();
    assert_eq!(p.state().unwrap().base_url, "http://localhost:11434");
    p.init(
        json!({"base_url": "http://o:1"})
            .as_object()
            .cloned()
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(p.state().unwrap().base_url, "http://o:1");
}

#[test]
fn metadata_and_models() {
    let p = Provider::new();
    assert_eq!(p.name(), "ollama");
    assert_eq!(p.version(), "1.0.0");
    let got: Vec<(String, i64, bool, bool)> = p
        .models()
        .into_iter()
        .map(|m| {
            (
                m.id,
                m.max_input_tokens,
                m.supports_tools,
                m.supports_vision,
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("llama3.3".to_owned(), 128_000, true, false),
            ("qwen3".to_owned(), 128_000, true, false),
            ("codestral".to_owned(), 32_000, false, false),
        ]
    );
}

#[tokio::test]
async fn complete_request_shape_and_response() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/generate"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(r#"{"response":"yo","done":true}"#),
        )
        .mount(&srv)
        .await;
    let p = init(json!({"base_url": srv.uri()})).await;
    let resp = p.complete(&req()).await.unwrap();
    assert_eq!(resp.content, "yo");
    assert_eq!(resp.stop_reason, "end_turn");
    assert_eq!(resp.usage.total_tokens, 0);

    let reqs = srv.received_requests().await.unwrap();
    assert_eq!(
        reqs[0].headers.get("content-type").unwrap(),
        "application/json"
    );
    let body: Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert_eq!(
        body,
        json!({
            "model": "llama3.3",
            "prompt": "be brief\nuser: hi\nassistant: hello\n",
            "stream": false,
        })
    );
}

#[tokio::test]
async fn explicit_model_is_used() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"response":""}"#))
        .mount(&srv)
        .await;
    let p = init(json!({"base_url": srv.uri()})).await;
    p.complete(&CompletionRequest {
        model: "qwen3".into(),
        ..Default::default()
    })
    .await
    .unwrap();
    let reqs = srv.received_requests().await.unwrap();
    let body: Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert_eq!(body["model"], "qwen3");
    assert_eq!(body["prompt"], "\n");
}

#[tokio::test]
async fn error_status_keeps_body() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(404).set_body_string("model not found"))
        .mount(&srv)
        .await;
    let p = init(json!({"base_url": srv.uri()})).await;
    let err = p.complete(&req()).await.unwrap_err();
    assert_eq!(err.to_string(), "ollama error (HTTP 404): model not found");
}

#[tokio::test]
async fn stream_wraps_complete() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"response":"abc"}"#))
        .mount(&srv)
        .await;
    let p = init(json!({"base_url": srv.uri()})).await;
    let events: Vec<_> = p.stream(&req()).await.unwrap().events.collect().await;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].event_type, StreamEventType::TextDelta);
    assert_eq!(events[0].delta, "abc");
    assert_eq!(events[1].event_type, StreamEventType::Done);
}

#[tokio::test]
async fn uninitialised_errors() {
    let err = Provider::new().complete(&req()).await.unwrap_err();
    assert!(err.to_string().contains("not initialised"));
}
