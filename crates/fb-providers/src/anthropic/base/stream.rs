//! Streaming `/v1/messages` call and SSE event mapping.

use std::collections::HashMap;
use std::io;

use fb_sdk::llmbase::streaming::pump;
use fb_sdk::llmbase::{EventMapper, SseEvent, SseParser, classify_http_error};
use fb_sdk::{
    CompletionRequest, Error, Result, StreamEvent, StreamEventType, StreamResponse, ToolCall,
};
use futures::StreamExt;
use serde::Deserialize;
use serde_json::Value;

use super::Provider;
use crate::util::{http_err, null_default, with_context};

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Envelope {
    #[serde(rename = "type", deserialize_with = "null_default")]
    kind: String,
    #[serde(deserialize_with = "null_default")]
    index: i64,
    #[serde(deserialize_with = "null_default")]
    delta: Delta,
    #[serde(deserialize_with = "null_default")]
    content_block: ContentBlockStart,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Delta {
    #[serde(rename = "type", deserialize_with = "null_default")]
    kind: String,
    #[serde(deserialize_with = "null_default")]
    text: String,
    #[serde(deserialize_with = "null_default")]
    partial_json: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ContentBlockStart {
    #[serde(rename = "type", deserialize_with = "null_default")]
    kind: String,
    #[serde(deserialize_with = "null_default")]
    id: String,
    #[serde(deserialize_with = "null_default")]
    name: String,
}

pub(super) async fn stream(p: &Provider, req: &CompletionRequest) -> Result<StreamResponse> {
    let mut api_req = p.build_request(req);
    api_req.stream = true;
    if let Some(gate) = p.gate() {
        gate(&mut api_req);
    }
    let body =
        serde_json::to_vec(&api_req).map_err(|e| Error::wrap("marshal stream request", e))?;

    let resp = p
        .runner()
        .do_post(&p.messages_url(), &p.stream_headers()?, body)
        .await
        .map_err(|e| with_context("anthropic stream", e))?;
    let status = resp.status();
    if status.as_u16() != 200 {
        let resp_body = resp.bytes().await.unwrap_or_default();
        let err = classify_http_error(status, &resp_body)
            .unwrap_or_else(|| Error::other(format!("unexpected http status {}", status.as_u16())));
        return Err(with_context("anthropic stream", err));
    }

    let chunks = resp
        .bytes_stream()
        .map(|r| r.map_err(|e| io::Error::other(http_err("read stream", e).to_string())));
    let events = pump(SseParser::from_chunks(chunks).events(), event_mapper());
    Ok(StreamResponse::new(events))
}

struct PendingTool {
    id: String,
    name: String,
    input: Vec<u8>,
}

/// Maps Anthropic SSE events to stream events. `tool_use` input deltas are
/// accumulated per content-block index and emitted as one `ToolCall` on
/// `content_block_stop`.
pub(super) fn event_mapper() -> EventMapper {
    let mut tools: HashMap<i64, PendingTool> = HashMap::new();
    Box::new(move |ev: SseEvent| {
        if ev.data.is_empty() {
            return Ok(Vec::new());
        }
        let env: Envelope = serde_json::from_slice(&ev.data)
            .map_err(|e| Error::wrap(format!("unmarshal stream event {:?}", ev.event), e))?;
        match env.kind.as_str() {
            "content_block_start" => {
                if env.content_block.kind == "tool_use" {
                    tools.insert(
                        env.index,
                        PendingTool {
                            id: env.content_block.id,
                            name: env.content_block.name,
                            input: Vec::new(),
                        },
                    );
                }
                Ok(Vec::new())
            }
            "content_block_delta" => match env.delta.kind.as_str() {
                "text_delta" => Ok(vec![StreamEvent {
                    event_type: StreamEventType::TextDelta,
                    delta: env.delta.text,
                    ..Default::default()
                }]),
                "input_json_delta" => {
                    if let Some(t) = tools.get_mut(&env.index) {
                        t.input.extend_from_slice(env.delta.partial_json.as_bytes());
                    }
                    Ok(Vec::new())
                }
                _ => Ok(Vec::new()),
            },
            "content_block_stop" => {
                let Some(t) = tools.remove(&env.index) else {
                    return Ok(Vec::new());
                };
                let input = if t.input.is_empty() {
                    Value::Object(serde_json::Map::new())
                } else {
                    serde_json::from_slice(&t.input).map_err(|e| {
                        Error::wrap(format!("parse tool_use input for {:?}", t.name), e)
                    })?
                };
                Ok(vec![StreamEvent {
                    event_type: StreamEventType::ToolCall,
                    tool_call: Some(ToolCall {
                        id: t.id,
                        name: t.name,
                        input,
                    }),
                    ..Default::default()
                }])
            }
            "message_stop" => Ok(vec![StreamEvent {
                event_type: StreamEventType::Done,
                ..Default::default()
            }]),
            _ => Ok(Vec::new()),
        }
    })
}
