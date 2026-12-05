//! Subscription-mode product limits applied to outgoing requests.

use serde_json::Value;
use tracing::warn;

use crate::anthropic::base::{BETA_CONTEXT_1M, Request, remove_betas};

const CACHE_CONTROL: &str = "cache_control";

/// Enforces subscription limits on an outgoing request: strips the
/// context-1m beta from a caller-supplied `anthropic-beta` extra and
/// `cache_control` fields from message content blocks. Each strip logs one
/// warning.
pub fn gate(rq: &mut Request) {
    strip_context_1m_beta(rq);
    strip_cache_control(rq);
}

fn strip_context_1m_beta(rq: &mut Request) {
    let Some(cur) = rq.extras.get("anthropic-beta").and_then(Value::as_str) else {
        return;
    };
    if cur.is_empty() || !cur.contains(BETA_CONTEXT_1M) {
        return;
    }
    let stripped = remove_betas(cur, &[BETA_CONTEXT_1M]);
    rq.extras
        .insert("anthropic-beta".to_owned(), Value::String(stripped));
    warn!("subscription auth does not support 1M context; falling back to 200K");
}

fn strip_cache_control(rq: &mut Request) {
    let mut stripped = false;
    for msg in &mut rq.messages {
        if !msg.content.to_string().contains(CACHE_CONTROL) {
            continue;
        }
        let Some(blocks) = msg.content.as_array_mut() else {
            warn!(
                error = "content is not an array of objects",
                "subscription gate: unparseable message content; leaving as-is"
            );
            continue;
        };
        if blocks.iter().any(|b| !b.is_object() && !b.is_null()) {
            warn!(
                error = "content is not an array of objects",
                "subscription gate: unparseable message content; leaving as-is"
            );
            continue;
        }
        let mut modified = false;
        for block in blocks.iter_mut().filter_map(Value::as_object_mut) {
            if block.remove(CACHE_CONTROL).is_some() {
                modified = true;
            }
        }
        stripped |= modified;
    }
    if stripped {
        warn!("prompt caching not supported on subscription auth; ignoring cache_control");
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::anthropic::base::{BETA_INTERLEAVED_THINKING, Message};

    #[test]
    fn strips_context_1m_beta() {
        let mut rq = Request::default();
        rq.extras.insert(
            "anthropic-beta".into(),
            Value::String(format!("{BETA_CONTEXT_1M},{BETA_INTERLEAVED_THINKING}")),
        );
        gate(&mut rq);
        let v = rq.extras["anthropic-beta"].as_str().unwrap();
        assert!(!v.contains(BETA_CONTEXT_1M));
        assert_eq!(v, BETA_INTERLEAVED_THINKING);
    }

    #[test]
    fn beta_untouched_when_absent_or_not_a_string() {
        let mut rq = Request::default();
        gate(&mut rq);
        assert!(rq.extras.is_empty());
        rq.extras.insert("anthropic-beta".into(), json!(5));
        gate(&mut rq);
        assert_eq!(rq.extras["anthropic-beta"], json!(5));
    }

    #[test]
    fn strips_cache_control() {
        let mut rq = Request {
            messages: vec![Message {
                role: "user".into(),
                content: json!([
                    {"type": "text", "text": "hi", "cache_control": {"type": "ephemeral"}}
                ]),
            }],
            ..Default::default()
        };
        gate(&mut rq);
        let s = rq.messages[0].content.to_string();
        assert!(!s.contains("cache_control"));
        assert!(s.contains(r#""text":"hi""#));
    }

    #[test]
    fn leaves_unparseable_and_plain_content_alone() {
        let cases = [
            json!("plain"),
            json!("mentions cache_control in prose"),
            json!({"cache_control": 1}),
        ];
        for content in cases {
            let mut rq = Request {
                messages: vec![Message {
                    role: "user".into(),
                    content: content.clone(),
                }],
                ..Default::default()
            };
            gate(&mut rq);
            assert_eq!(rq.messages[0].content, content);
        }
    }
}
