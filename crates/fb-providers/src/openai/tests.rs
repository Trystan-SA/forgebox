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
    p.init(json!({"api_key": "sk-oa"}).as_object().cloned().unwrap())
        .await
        .unwrap();
    p
}

fn req() -> CompletionRequest {
    CompletionRequest {
        system_prompt: "sys".into(),
        max_tokens: 321,
        messages: vec![Message {
            role: "user".into(),
            content: "hi".into(),
            tool_results: vec![ToolResult {
                tool_call_id: "t".into(),
                content: "out".into(),
                is_error: false,
            }],
            ..Default::default()
        }],
        tools: vec![ToolDef {
            name: "bash".into(),
            description: "run".into(),
            input_schema: json!({"type": "object"}).as_object().cloned().unwrap(),
        }],
        ..Default::default()
    }
}

const RESPONSE: &str = r#"{"choices":[{"message":{"content":null,"tool_calls":[{"id":"c1","type":"function","function":{"name":"bash","arguments":"{\"cmd\":\"ls\"}"}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":3,"completion_tokens":4,"total_tokens":7}}"#;

#[tokio::test]
async fn init_requires_api_key() {
    for cfg in [json!({}), json!({"api_key": ""}), json!({"api_key": 1})] {
        let err = Provider::new()
            .init(cfg.as_object().cloned().unwrap())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("openai: api_key is required"));
    }
}

#[tokio::test]
async fn metadata_and_models() {
    let p = Provider::new();
    assert_eq!(p.name(), "openai");
    assert_eq!(p.version(), "1.0.0");
    let got: Vec<(String, i64, i64, bool)> = p
        .models()
        .into_iter()
        .map(|m| {
            (
                m.id,
                m.max_input_tokens,
                m.max_output_tokens,
                m.supports_vision,
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("gpt-4.1".to_owned(), 1_047_576, 32768, true),
            ("gpt-4.1-mini".to_owned(), 1_047_576, 16384, true),
            ("gpt-4.1-nano".to_owned(), 1_047_576, 16384, false),
            ("o3".to_owned(), 200_000, 100_000, true),
        ]
    );
}

#[tokio::test]
async fn complete_request_shape_and_response() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_string(RESPONSE))
        .mount(&srv)
        .await;
    let resp = init(&srv.uri()).await.complete(&req()).await.unwrap();
    assert_eq!(resp.content, "");
    assert_eq!(resp.stop_reason, "tool_calls");
    assert_eq!(resp.usage.total_tokens, 7);
    assert_eq!(resp.tool_calls.len(), 1);
    assert_eq!(resp.tool_calls[0].id, "c1");
    assert_eq!(resp.tool_calls[0].input, json!({"cmd": "ls"}));

    let reqs = srv.received_requests().await.unwrap();
    let r = &reqs[0];
    assert_eq!(r.headers.get("authorization").unwrap(), "Bearer sk-oa");
    assert_eq!(r.headers.get("content-type").unwrap(), "application/json");
    let body: Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(
        body,
        json!({
            "model": "gpt-4.1",
            "messages": [
                {"role": "system", "content": "sys"},
                {"role": "user", "content": "hiout\n"},
            ],
            "tools": [{"type": "function", "function": {
                "name": "bash", "description": "run", "parameters": {"type": "object"}}}],
            "max_completion_tokens": 321,
        })
    );
}

#[tokio::test]
async fn minimal_request_omits_optional_fields() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"choices":[]}"#))
        .mount(&srv)
        .await;
    let resp = init(&srv.uri())
        .await
        .complete(&CompletionRequest {
            model: "o3".into(),
            messages: vec![Message {
                role: "user".into(),
                content: "x".into(),
                ..Default::default()
            }],
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(resp.stop_reason, "error", "no choices");
    let reqs = srv.received_requests().await.unwrap();
    let body: Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert_eq!(
        body,
        json!({"model": "o3", "messages": [{"role": "user", "content": "x"}]})
    );
}

#[tokio::test]
async fn empty_schema_serialises_as_empty_object() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"choices":[]}"#))
        .mount(&srv)
        .await;
    let mut r = req();
    r.tools[0].input_schema = Default::default();
    init(&srv.uri()).await.complete(&r).await.unwrap();
    let reqs = srv.received_requests().await.unwrap();
    let body: Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert_eq!(body["tools"][0]["function"]["parameters"], json!({}));
}

#[tokio::test]
async fn error_status_keeps_body() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(429).set_body_string("slow"))
        .mount(&srv)
        .await;
    let err = init(&srv.uri()).await.complete(&req()).await.unwrap_err();
    assert_eq!(err.to_string(), "openai API error (HTTP 429): slow");
}

#[tokio::test]
async fn stream_wraps_complete() {
    let srv = MockServer::start().await;
    let body = r#"{"choices":[{"message":{"content":"hello"},"finish_reason":"stop"}],"usage":{"prompt_tokens":1,"completion_tokens":2,"total_tokens":3}}"#;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string(body))
        .mount(&srv)
        .await;
    let events: Vec<_> = init(&srv.uri())
        .await
        .stream(&req())
        .await
        .unwrap()
        .events
        .collect()
        .await;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].event_type, StreamEventType::TextDelta);
    assert_eq!(events[0].delta, "hello");
    assert_eq!(events[1].event_type, StreamEventType::Done);
    assert_eq!(events[1].usage.map(|u| u.total_tokens), Some(3));
}

#[tokio::test]
async fn stream_emits_tool_calls_and_skips_empty_text() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string(RESPONSE))
        .mount(&srv)
        .await;
    let events: Vec<_> = init(&srv.uri())
        .await
        .stream(&req())
        .await
        .unwrap()
        .events
        .collect()
        .await;
    let kinds: Vec<_> = events.iter().map(|e| e.event_type).collect();
    assert_eq!(kinds, [StreamEventType::ToolCall, StreamEventType::Done]);
    assert_eq!(events[0].tool_call.as_ref().unwrap().name, "bash");
}

#[tokio::test]
async fn stream_propagates_complete_error() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500).set_body_string("x"))
        .mount(&srv)
        .await;
    assert!(init(&srv.uri()).await.stream(&req()).await.is_err());
}
