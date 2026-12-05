//! Text embedding: the [`Embedder`] trait, the OpenAI implementation and a
//! deterministic mock.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use fb_sdk::llmbase::{HttpOptions, HttpRunner};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use serde_json::json;

const OPENAI_EMBEDDINGS_URL: &str = "https://api.openai.com/v1/embeddings";

/// Computes vector embeddings for text.
#[async_trait]
pub trait Embedder: Send + Sync {
    /// Embeds `text`. Dropping the future cancels the call.
    async fn embed(&self, text: &str) -> fb_sdk::Result<Vec<f32>>;
    /// Length of the vectors this embedder produces.
    fn dimension(&self) -> usize;
}

/// Calls the OpenAI embeddings API.
#[derive(Debug)]
pub struct OpenAiEmbedder {
    api_key: String,
    model: String,
    dimension: usize,
    url: String,
    http: HttpRunner,
}

impl OpenAiEmbedder {
    /// Creates an embedder for `model`; `text-embedding-3-large` has 3072
    /// dimensions, every other model 1536.
    pub fn new(api_key: impl Into<String>, model: impl Into<String>) -> fb_sdk::Result<Self> {
        let model = model.into();
        let dimension = if model == "text-embedding-3-large" {
            3072
        } else {
            1536
        };
        let http = HttpRunner::new(HttpOptions {
            timeout: Duration::from_secs(30),
            ..HttpOptions::default()
        })?;
        Ok(Self {
            api_key: api_key.into(),
            model,
            dimension,
            url: OPENAI_EMBEDDINGS_URL.to_owned(),
            http,
        })
    }

    /// Overrides the endpoint URL (used to point tests at a local server).
    #[must_use]
    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        self.url = url.into();
        self
    }
}

fn http_err(context: &str, err: impl std::fmt::Display) -> fb_sdk::Error {
    fb_sdk::Error::Http {
        context: format!("{context}: {err}"),
        source: None,
    }
}

#[async_trait]
impl Embedder for OpenAiEmbedder {
    async fn embed(&self, text: &str) -> fb_sdk::Result<Vec<f32>> {
        let body = serde_json::to_vec(&json!({"model": self.model, "input": text}))
            .map_err(|e| fb_sdk::Error::wrap("marshal embedding request", e))?;

        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        let auth = HeaderValue::from_str(&format!("Bearer {}", self.api_key))
            .map_err(|e| http_err("build embedding request", e))?;
        headers.insert(AUTHORIZATION, auth);

        let resp = self
            .http
            .do_post(&self.url, &headers, body)
            .await
            .map_err(|e| http_err("embedding API call", e))?;
        let status = resp.status();
        let body = resp
            .bytes()
            .await
            .map_err(|e| http_err("read embedding response", e))?;

        if status.as_u16() != 200 {
            return Err(http_err(
                &format!("embedding API error (HTTP {})", status.as_u16()),
                String::from_utf8_lossy(&body),
            ));
        }

        let result: serde_json::Value =
            serde_json::from_slice(&body).map_err(|e| http_err("parse embedding response", e))?;
        let first = result
            .get("data")
            .and_then(|d| d.as_array())
            .and_then(|d| d.first())
            .ok_or_else(|| fb_sdk::Error::other("empty embedding response"))?;
        let embedding = first
            .get("embedding")
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        let embedding: Option<Vec<f32>> = serde_json::from_value(embedding)
            .map_err(|e| http_err("parse embedding response", e))?;
        Ok(embedding.unwrap_or_default())
    }

    fn dimension(&self) -> usize {
        self.dimension
    }
}

/// Test double returning a fixed-dimension vector derived from the text length.
#[derive(Debug)]
pub struct MockEmbedder {
    dim: usize,
    called: AtomicUsize,
}

impl MockEmbedder {
    /// Creates a mock embedder of the given dimension.
    pub fn new(dim: usize) -> Self {
        Self {
            dim,
            called: AtomicUsize::new(0),
        }
    }

    /// Number of `embed` calls so far.
    pub fn calls(&self) -> usize {
        self.called.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl Embedder for MockEmbedder {
    async fn embed(&self, text: &str) -> fb_sdk::Result<Vec<f32>> {
        self.called.fetch_add(1, Ordering::SeqCst);
        Ok((0..self.dim)
            .map(|i| (text.len() + i) as f32 / self.dim as f32)
            .collect())
    }

    fn dimension(&self) -> usize {
        self.dim
    }
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    #[tokio::test]
    async fn mock_embedder() {
        let emb = MockEmbedder::new(4);
        let vec = emb.embed("test").await.unwrap();
        assert_eq!(vec.len(), 4);
        assert_eq!(emb.calls(), 1);
        assert_eq!(emb.dimension(), 4);
    }

    #[tokio::test]
    async fn mock_embedder_deterministic_output() {
        let emb = MockEmbedder::new(8);
        let a = emb.embed("hello").await.unwrap();
        let b = emb.embed("hello").await.unwrap();
        assert_eq!(a, b);
        assert_eq!(a[1], 6.0 / 8.0);
    }

    #[test]
    fn openai_dimensions() {
        let cases = [
            ("text-embedding-3-small", 1536),
            ("text-embedding-3-large", 3072),
            ("anything", 1536),
        ];
        for (model, want) in cases {
            let emb = OpenAiEmbedder::new("k", model).unwrap();
            assert_eq!(emb.dimension(), want, "{model}");
        }
    }

    async fn embed_against(template: ResponseTemplate) -> fb_sdk::Result<Vec<f32>> {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/embeddings"))
            .and(header("authorization", "Bearer secret"))
            .respond_with(template)
            .mount(&server)
            .await;
        let emb = OpenAiEmbedder::new("secret", "text-embedding-3-small")
            .unwrap()
            .with_url(format!("{}/v1/embeddings", server.uri()));
        emb.embed("hi").await
    }

    #[tokio::test]
    async fn openai_success_and_failures() {
        let ok =
            ResponseTemplate::new(200).set_body_json(json!({"data": [{"embedding": [0.5, 0.25]}]}));
        assert_eq!(embed_against(ok).await.unwrap(), vec![0.5, 0.25]);

        let empty = ResponseTemplate::new(200).set_body_json(json!({"data": []}));
        let err = embed_against(empty).await.unwrap_err();
        assert_eq!(err.to_string(), "empty embedding response");

        let bad = ResponseTemplate::new(401).set_body_string("nope");
        let err = embed_against(bad).await.unwrap_err();
        assert_eq!(err.to_string(), "embedding API error (HTTP 401): nope");

        let garbage = ResponseTemplate::new(200).set_body_string("not json");
        let err = embed_against(garbage).await.unwrap_err();
        assert!(err.to_string().starts_with("parse embedding response"));
    }
}
