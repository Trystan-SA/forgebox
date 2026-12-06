use std::time::Duration;

use bytes::Bytes;
use reqwest::StatusCode;
use reqwest::header::HeaderMap;

use crate::error::{Error, Result};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
const DEFAULT_RETRY_DELAY: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy, Default)]
pub struct HttpOptions {
    pub timeout: Duration,
    pub max_retries: u32,
    pub retry_delay: Duration,
}

#[derive(Debug, Clone)]
pub struct HttpRunner {
    client: reqwest::Client,
    max_retries: u32,
    retry_delay: Duration,
}

impl HttpRunner {
    pub fn new(opts: HttpOptions) -> Result<Self> {
        let timeout = if opts.timeout.is_zero() {
            DEFAULT_TIMEOUT
        } else {
            opts.timeout
        };
        let retry_delay = if opts.retry_delay.is_zero() {
            DEFAULT_RETRY_DELAY
        } else {
            opts.retry_delay
        };
        let client = reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .map_err(|source| Error::Http {
                context: "build http client".into(),
                source: Some(source),
            })?;
        Ok(Self {
            client,
            max_retries: opts.max_retries,
            retry_delay,
        })
    }

    pub async fn do_post(
        &self,
        url: &str,
        headers: &HeaderMap,
        body: impl Into<Bytes>,
    ) -> Result<reqwest::Response> {
        let body: Bytes = body.into();
        let mut last_err: Option<Error> = None;
        for attempt in 0..=self.max_retries {
            if attempt > 0 {
                tokio::time::sleep(self.retry_delay).await;
            }
            let resp = self
                .client
                .post(url)
                .headers(headers.clone())
                .body(body.clone())
                .send()
                .await;
            let resp = match resp {
                Ok(resp) => resp,
                Err(source) => {
                    last_err = Some(Error::Http {
                        context: format!("http do: {source}"),
                        source: Some(source),
                    });
                    continue;
                }
            };
            let status = resp.status();
            if status.is_server_error() {
                let code = status.as_u16();
                last_err = Some(match resp.bytes().await {
                    Ok(body) => classify_http_error(status, &body)
                        .unwrap_or_else(|| Error::Transient(format!("http {code}"))),
                    Err(err) => Error::Transient(format!(
                        "http {code}; the body could not be read: {}",
                        err.without_url()
                    )),
                });
                continue;
            }
            return Ok(resp);
        }
        Err(last_err.unwrap_or_else(|| Error::other("http: exhausted retries")))
    }
}

pub fn classify_http_error(status: StatusCode, body: &[u8]) -> Option<Error> {
    let code = status.as_u16();
    if (200..300).contains(&code) {
        return None;
    }
    let body = String::from_utf8_lossy(body);
    let body = body.trim();
    let detail = format!("http {code}: {body}");
    Some(match code {
        401 | 403 => Error::Auth(detail),
        429 => Error::RateLimit(detail),
        400 if body.contains("context_length_exceeded") => Error::InputTooLarge(detail),
        500..=599 => Error::Transient(detail),
        _ => Error::Http {
            context: detail,
            source: None,
        },
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use reqwest::StatusCode;
    use wiremock::matchers::{body_string, method};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::error::ErrorKind;

    #[tokio::test]
    async fn runner_success() {
        let srv = MockServer::start().await;
        Mock::given(method("POST"))
            .and(body_string(r#"{"hello":"world"}"#))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"ok":true}"#))
            .expect(1)
            .mount(&srv)
            .await;

        let runner = HttpRunner::new(HttpOptions {
            timeout: Duration::from_secs(2),
            max_retries: 0,
            ..Default::default()
        })
        .unwrap();
        let resp = runner
            .do_post(&srv.uri(), &HeaderMap::new(), r#"{"hello":"world"}"#)
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn runner_retry_on_5xx() {
        let srv = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(502))
            .up_to_n_times(2)
            .with_priority(1)
            .mount(&srv)
            .await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200))
            .with_priority(2)
            .mount(&srv)
            .await;

        let runner = HttpRunner::new(HttpOptions {
            timeout: Duration::from_secs(2),
            max_retries: 3,
            retry_delay: Duration::from_millis(1),
        })
        .unwrap();
        let resp = runner
            .do_post(&srv.uri(), &HeaderMap::new(), "{}")
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(srv.received_requests().await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn runner_gives_transient_after_exhausting_retries() {
        let srv = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&srv)
            .await;
        let runner = HttpRunner::new(HttpOptions {
            max_retries: 1,
            retry_delay: Duration::from_millis(1),
            ..Default::default()
        })
        .unwrap();
        let err = runner
            .do_post(&srv.uri(), &HeaderMap::new(), "{}")
            .await
            .unwrap_err();
        assert_eq!(err.kind(), Some(ErrorKind::Transient));
        assert_eq!(srv.received_requests().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn the_last_server_error_carries_what_the_server_said() {
        let cases = [
            (
                503,
                "overloaded, retry later",
                "http 503: overloaded, retry later",
            ),
            (500, "", "http 500: "),
        ];
        for (status, body, want) in cases {
            let srv = MockServer::start().await;
            Mock::given(method("POST"))
                .respond_with(ResponseTemplate::new(status).set_body_string(body))
                .mount(&srv)
                .await;
            let runner = HttpRunner::new(HttpOptions {
                max_retries: 0,
                ..Default::default()
            })
            .unwrap();
            let err = runner
                .do_post(&srv.uri(), &HeaderMap::new(), "{}")
                .await
                .unwrap_err();
            assert_eq!(err.kind(), Some(ErrorKind::Transient), "{status}");
            assert!(err.to_string().contains(want), "{status}: {err}");
        }
    }

    #[test]
    fn classify() {
        let cases: [(u16, &str, Option<ErrorKind>); 7] = [
            (401, "unauthorized", Some(ErrorKind::Auth)),
            (403, "forbidden", Some(ErrorKind::Auth)),
            (429, "rate limited", Some(ErrorKind::RateLimit)),
            (
                400,
                "context_length_exceeded for model",
                Some(ErrorKind::InputTooLarge),
            ),
            (400, "some other 400", None),
            (500, "boom", Some(ErrorKind::Transient)),
            (502, "bad gateway", Some(ErrorKind::Transient)),
        ];
        for (status, body, want) in cases {
            let err = classify_http_error(StatusCode::from_u16(status).unwrap(), body.as_bytes())
                .unwrap_or_else(|| panic!("status {status} must be an error"));
            assert_eq!(err.kind(), want, "status {status}: {err}");
            assert!(err.to_string().contains(&format!("http {status}: {body}")));
        }
    }

    #[test]
    fn classify_success_is_none() {
        assert!(classify_http_error(StatusCode::OK, b"x").is_none());
        assert!(classify_http_error(StatusCode::NO_CONTENT, b"").is_none());
    }
}
