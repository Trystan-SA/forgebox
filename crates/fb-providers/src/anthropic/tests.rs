use fb_sdk::{
    CompletionRequest, Message, Plugin, ProviderPlugin, StreamEventType, ToolDef, ToolResult,
};
use futures::StreamExt;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;

async fn init(base_url: &str) -> Provider {
    let p = Provider::with_base_url(base_url);
    let cfg = json!({"api_key": "sk-test"}).as_object().cloned().unwrap();
    p.init(cfg).await.unwrap();
    p
}

fn req() -> CompletionRequest {
    CompletionRequest {
        system_prompt: "sys".into(),
        messages: vec![
            Message {
                role: "user".into(),
                content: "hi".into(),
                tool_results: vec![ToolResult {
                    tool_call_id: "t".into(),
                    content: "out".into(),
                    is_error: false,
                }],
                ..Default::default()
            },
            Message {
                role: "system".into(),
                content: "dropped".into(),
                ..Default::default()
            },
        ],
        tools: vec![ToolDef {
            name: "n".into(),
            description: "d".into(),
            input_schema: Default::default(),
        }],
        ..Default::default()
    }
}

#[tokio::test]
async fn init_requires_api_key() {
    let cases = [json!({}), json!({"api_key": ""}), json!({"api_key": 5})];
    for cfg in cases {
        let err = Provider::new()
            .init(cfg.as_object().cloned().unwrap())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("anthropic: api_key is required"));
    }
    assert_eq!(Provider::new().name(), "anthropic");
    assert_eq!(Provider::new().version(), "1.0.0");
    assert_eq!(Provider::new().models().len(), 3);
}

#[tokio::test]
async fn uninitialised_provider_errors() {
    let err = Provider::new().complete(&req()).await.unwrap_err();
    assert!(err.to_string().contains("not initialised"));
}

#[tokio::test]
async fn complete_request_shape_and_response() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"content":[{"type":"text","text":"a"},{"type":"text","text":"b"},{"type":"tool_use","id":"t1","name":"n","input":{"x":1}}],"stop_reason":"tool_use","usage":{"input_tokens":4,"output_tokens":6}}"#,
        ))
        .mount(&srv)
        .await;
    let p = init(&srv.uri()).await;
    let resp = p.complete(&req()).await.unwrap();
    assert_eq!(resp.content, "ab");
    assert_eq!(resp.stop_reason, "tool_use");
    assert_eq!(resp.usage.total_tokens, 10);
    assert_eq!(resp.tool_calls[0].input, json!({"x": 1}));

    let reqs = srv.received_requests().await.unwrap();
    let r = &reqs[0];
    assert_eq!(r.headers.get("x-api-key").unwrap(), "sk-test");
    assert_eq!(r.headers.get("anthropic-version").unwrap(), "2023-06-01");
    assert_eq!(r.headers.get("content-type").unwrap(), "application/json");
    assert!(r.headers.get("anthropic-beta").is_none());
    let body: Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(
        body,
        json!({
            "model": "claude-sonnet-4-6",
            "messages": [{"role": "user", "content": "hiout\n"}],
            "system": "sys",
            "max_tokens": 4096,
            "tools": [{"name": "n", "description": "d",
                       "input_schema": {"type": "object", "properties": {}}}],
        })
    );
}

#[tokio::test]
async fn complete_error_message_keeps_status_and_body() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500).set_body_string("boom"))
        .mount(&srv)
        .await;
    let err = init(&srv.uri()).await.complete(&req()).await.unwrap_err();
    assert_eq!(err.to_string(), "anthropic API error (HTTP 500): boom");
}

#[tokio::test]
async fn stream_emits_raw_body_as_one_delta_then_done() {
    let srv = MockServer::start().await;
    let sse = "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string(sse))
        .mount(&srv)
        .await;
    let p = init(&srv.uri()).await;
    let events: Vec<_> = p.stream(&req()).await.unwrap().events.collect().await;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].event_type, StreamEventType::TextDelta);
    assert_eq!(events[0].delta, sse);
    assert_eq!(events[1].event_type, StreamEventType::Done);

    let reqs = srv.received_requests().await.unwrap();
    let body: Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert_eq!(body["stream"], json!(true));
}

#[tokio::test]
async fn stream_http_error() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(401).set_body_string("nope"))
        .mount(&srv)
        .await;
    let err = init(&srv.uri()).await.stream(&req()).await.unwrap_err();
    assert_eq!(err.to_string(), "anthropic API error (HTTP 401): nope");
}
