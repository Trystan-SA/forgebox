use std::time::Duration;

use fb_sdk::llmbase::auth::ApiKeyAuth;
use fb_sdk::{CompletionRequest, ErrorKind, Message as SdkMessage, StreamEventType, ToolDef};
use futures::StreamExt;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;

pub(crate) const SAMPLE_SSE: &str = concat!(
    "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"x\"}}\n\n",
    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"hel\"}}\n\n",
    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"lo\"}}\n\n",
    "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
);

fn api_key_opts(base_url: &str) -> Options {
    let mut o = Options::new(Arc::new(ApiKeyAuth::new("x-api-key", "k")));
    o.base_url = base_url.to_owned();
    o
}

fn user(content: &str) -> SdkMessage {
    SdkMessage {
        role: "user".into(),
        content: content.into(),
        ..Default::default()
    }
}

fn hi() -> CompletionRequest {
    CompletionRequest {
        messages: vec![user("hi")],
        ..Default::default()
    }
}

#[test]
fn build_request() {
    let mut opts = api_key_opts("http://example.invalid");
    opts.betas = API_KEY_BETAS.iter().map(|s| (*s).to_owned()).collect();
    let b = Provider::new(opts).unwrap();

    let schema = json!({"type": "object"}).as_object().cloned().unwrap();
    let req = CompletionRequest {
        model: "claude-sonnet-4-6".into(),
        system_prompt: "you are helpful".into(),
        messages: vec![
            user("hi"),
            SdkMessage {
                role: "assistant".into(),
                content: "hello".into(),
                ..Default::default()
            },
            SdkMessage {
                role: "system".into(),
                content: "ignored".into(),
                ..Default::default()
            },
        ],
        max_tokens: 1000,
        tools: vec![ToolDef {
            name: "echo".into(),
            description: "echo".into(),
            input_schema: schema,
        }],
        ..Default::default()
    };
    let out = b.build_request(&req);
    assert_eq!(out.model, "claude-sonnet-4-6");
    assert_eq!(out.system, "you are helpful");
    assert_eq!(out.max_tokens, 1000);
    assert_eq!(out.messages.len(), 2, "system messages must be excluded");
    assert_eq!(out.messages[0].role, "user");
    assert_eq!(out.tools.len(), 1);
    assert_eq!(out.tools[0].name, "echo");
}

#[test]
fn build_request_defaults() {
    let b = Provider::new(api_key_opts("http://x")).unwrap();
    let out = b.build_request(&hi());
    assert_eq!(out.model, "claude-sonnet-4-6", "default model");
    assert_eq!(out.max_tokens, 4096, "default max tokens");
}

#[test]
fn build_request_wire_shape() {
    let b = Provider::new(api_key_opts("http://x")).unwrap();
    let req = CompletionRequest {
        system_prompt: "sys".into(),
        messages: vec![user("hi")],
        tools: vec![
            ToolDef {
                name: "noschema".into(),
                description: "d".into(),
                input_schema: Default::default(),
            },
            ToolDef {
                name: "bash".into(),
                description: "run".into(),
                input_schema: json!({"type":"object","properties":{"cmd":{"type":"string"}}})
                    .as_object()
                    .cloned()
                    .unwrap(),
            },
        ],
        ..Default::default()
    };
    let got = serde_json::to_value(b.build_request(&req)).unwrap();
    assert_eq!(
        got,
        json!({
            "model": "claude-sonnet-4-6",
            "messages": [{"role": "user", "content": "hi"}],
            "system": "sys",
            "max_tokens": 4096,
            "tools": [
                {"name": "noschema", "description": "d",
                 "input_schema": {"type": "object", "properties": {}}},
                {"name": "bash", "description": "run",
                 "input_schema": {"type":"object","properties":{"cmd":{"type":"string"}}}},
            ],
        })
    );
    let no_tools = serde_json::to_value(b.build_request(&hi())).unwrap();
    assert_eq!(
        no_tools,
        json!({
            "model": "claude-sonnet-4-6",
            "messages": [{"role": "user", "content": "hi"}],
            "max_tokens": 4096,
        }),
        "empty system/tools/stream are omitted"
    );
}

#[tokio::test]
async fn complete_happy_path() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"x","content":[{"type":"text","text":"hello"},{"type":"tool_use","id":"t1","name":"bash","input":{"cmd":"ls"}}],"stop_reason":"end_turn","usage":{"input_tokens":1,"output_tokens":2}}"#,
        ))
        .expect(1)
        .mount(&srv)
        .await;

    let mut opts = api_key_opts(&srv.uri());
    opts.betas = API_KEY_BETAS.iter().map(|s| (*s).to_owned()).collect();
    opts.timeout = Duration::from_secs(2);
    let b = Provider::new(opts).unwrap();

    let resp = b.complete(&hi()).await.unwrap();
    assert_eq!(resp.content, "hello");
    assert_eq!(resp.stop_reason, "end_turn");
    assert_eq!(resp.usage.input_tokens, 1);
    assert_eq!(resp.usage.output_tokens, 2);
    assert_eq!(resp.usage.total_tokens, 3);
    assert_eq!(resp.tool_calls.len(), 1);
    assert_eq!(resp.tool_calls[0].id, "t1");
    assert_eq!(resp.tool_calls[0].input, json!({"cmd": "ls"}));

    let reqs = srv.received_requests().await.unwrap();
    let r = &reqs[0];
    assert_eq!(r.headers.get("x-api-key").unwrap(), "k");
    assert_eq!(r.headers.get("anthropic-version").unwrap(), "2023-06-01");
    assert_eq!(r.headers.get("content-type").unwrap(), "application/json");
    assert_eq!(
        r.headers.get("anthropic-beta").unwrap(),
        "fine-grained-tool-streaming-2025-05-14, interleaved-thinking-2025-05-14"
    );
    let body: Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(body["model"], "claude-sonnet-4-6");
    assert_eq!(
        body,
        json!({
            "model": "claude-sonnet-4-6",
            "messages": [{"role": "user", "content": "hi"}],
            "max_tokens": 4096,
        })
    );
}

#[tokio::test]
async fn complete_no_beta_header_without_betas() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"content":[],"usage":{}}"#))
        .mount(&srv)
        .await;
    let b = Provider::new(api_key_opts(&srv.uri())).unwrap();
    b.complete(&hi()).await.unwrap();
    let reqs = srv.received_requests().await.unwrap();
    assert!(reqs[0].headers.get("anthropic-beta").is_none());
}

#[tokio::test]
async fn complete_error_classification() {
    let cases = [
        (401, ErrorKind::Auth),
        (429, ErrorKind::RateLimit),
        (503, ErrorKind::Transient),
    ];
    for (status, want) in cases {
        let srv = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).set_body_string(r#"{"error":"x"}"#))
            .mount(&srv)
            .await;
        let b = Provider::new(api_key_opts(&srv.uri())).unwrap();
        let err = b.complete(&hi()).await.unwrap_err();
        assert_eq!(err.kind(), Some(want), "status {status}: {err}");
    }
}

#[tokio::test]
async fn complete_auth_error_message() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(401).set_body_string(r#"{"error":"invalid_api_key"}"#))
        .mount(&srv)
        .await;
    let b = Provider::new(api_key_opts(&srv.uri())).unwrap();
    let err = b.complete(&hi()).await.unwrap_err();
    assert_eq!(err.kind(), Some(ErrorKind::Auth));
    assert!(err.to_string().starts_with("anthropic complete: http 401"));
}

#[tokio::test]
async fn complete_gate_request() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"content":[{"type":"text","text":"ok"}],"stop_reason":"end_turn","usage":{}}"#,
        ))
        .mount(&srv)
        .await;
    let mut opts = api_key_opts(&srv.uri());
    opts.gate_request = Some(Arc::new(|rq: &mut Request| rq.system.clear()));
    let b = Provider::new(opts).unwrap();
    let req = CompletionRequest {
        system_prompt: "should be stripped by gate".into(),
        ..hi()
    };
    b.complete(&req).await.unwrap();
    let reqs = srv.received_requests().await.unwrap();
    let body = String::from_utf8_lossy(&reqs[0].body);
    assert!(!body.contains("should be stripped by gate"));
}

#[tokio::test]
async fn stream_text_deltas() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(SAMPLE_SSE),
        )
        .mount(&srv)
        .await;

    let b = Provider::new(api_key_opts(&srv.uri())).unwrap();
    let resp = b.stream(&hi()).await.unwrap();
    let events: Vec<_> = resp.events.collect().await;

    let deltas: Vec<&str> = events
        .iter()
        .filter(|e| e.event_type == StreamEventType::TextDelta)
        .map(|e| e.delta.as_str())
        .collect();
    assert_eq!(deltas, ["hel", "lo"]);
    assert!(
        events
            .iter()
            .all(|e| e.event_type != StreamEventType::Error),
        "unexpected error event"
    );
    assert_eq!(
        events.last().map(|e| e.event_type),
        Some(StreamEventType::Done),
        "must end with Done"
    );

    let reqs = srv.received_requests().await.unwrap();
    assert_eq!(reqs[0].headers.get("accept").unwrap(), "text/event-stream");
    let body: Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert_eq!(body["stream"], json!(true));
}

#[tokio::test]
async fn stream_tool_use_accumulates_input() {
    let sse = concat!(
        "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"t1\",\"name\":\"bash\"}}\n\n",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"cmd\\\":\"}}\n\n",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"\\\"ls\\\"}\"}}\n\n",
        "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":1}\n\n",
        "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"tool_use\",\"id\":\"t2\",\"name\":\"noargs\"}}\n\n",
        "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":2}\n\n",
        "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\",\"stop_sequence\":null},\"usage\":{\"output_tokens\":5}}\n\n",
        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
    );
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string(sse))
        .mount(&srv)
        .await;
    let b = Provider::new(api_key_opts(&srv.uri())).unwrap();
    let events: Vec<_> = b.stream(&hi()).await.unwrap().events.collect().await;

    let calls: Vec<_> = events.iter().filter_map(|e| e.tool_call.as_ref()).collect();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        (calls[0].id.as_str(), calls[0].name.as_str()),
        ("t1", "bash")
    );
    assert_eq!(calls[0].input, json!({"cmd": "ls"}));
    assert_eq!(calls[1].input, json!({}));
    assert_eq!(
        events.last().map(|e| e.event_type),
        Some(StreamEventType::Done)
    );
    assert_eq!(events.len(), 3);
}

#[tokio::test]
async fn stream_bad_event_yields_error_event() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string("event: x\ndata: {not json\n\n"))
        .mount(&srv)
        .await;
    let b = Provider::new(api_key_opts(&srv.uri())).unwrap();
    let events: Vec<_> = b.stream(&hi()).await.unwrap().events.collect().await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type, StreamEventType::Error);
}

#[tokio::test]
async fn stream_http_error() {
    let srv = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(429).set_body_string("slow down"))
        .mount(&srv)
        .await;
    let b = Provider::new(api_key_opts(&srv.uri())).unwrap();
    let err = b.stream(&hi()).await.unwrap_err();
    assert_eq!(err.kind(), Some(ErrorKind::RateLimit));
    assert!(err.to_string().starts_with("anthropic stream: http 429"));
}
