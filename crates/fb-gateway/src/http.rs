//! JSON request and response plumbing with the exact wire behaviour of the Go
//! gateway: `json.NewEncoder(w).Encode` output (HTML-escaped, newline
//! terminated), `{"error": "..."}` bodies, and a lenient request decoder.

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

/// An error answered as `{"error": "<message>"}` with a status code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    /// HTTP status.
    pub status: StatusCode,
    /// Text of the `error` field.
    pub message: String,
}

impl ApiError {
    /// An error with `status` and `message`.
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    /// 400.
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, message)
    }

    /// 401 `invalid token`.
    pub fn invalid_token() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "invalid token")
    }

    /// 500.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, message)
    }

    /// 404 when `err` is a missing record, 500 with `internal` otherwise.
    ///
    /// The Go handlers answered 404 for every store error on a lookup; a
    /// database failure is not a missing record, so it is logged and
    /// answered 500 here.
    pub fn from_lookup(err: &fb_sdk::Error, what: &str, not_found: &str, internal: &str) -> Self {
        if matches!(err, fb_sdk::Error::NotFound(_)) {
            Self::new(StatusCode::NOT_FOUND, not_found)
        } else {
            tracing::error!(error = %err, what, "lookup failed");
            Self::internal(internal)
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        json_response(self.status, &serde_json::json!({ "error": self.message }))
    }
}

/// Result of a handler.
pub type ApiResult = Result<Response, ApiError>;

/// Encodes like Go's `json.Encoder`: `<`, `>`, `&`, U+2028 and U+2029 escaped
/// inside strings, followed by a newline.
pub fn encode_go_json<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, serde_json::Error> {
    let mut out = marshal_go_json(value)?;
    out.push(b'\n');
    Ok(out)
}

/// Encodes like Go's `json.Marshal` (no trailing newline).
pub fn marshal_go_json<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, serde_json::Error> {
    let raw = serde_json::to_vec(value)?;
    let mut out = Vec::with_capacity(raw.len() + 1);
    let mut i = 0;
    while i < raw.len() {
        match raw[i] {
            b'<' => out.extend_from_slice(b"\\u003c"),
            b'>' => out.extend_from_slice(b"\\u003e"),
            b'&' => out.extend_from_slice(b"\\u0026"),
            0xE2 if raw.get(i + 1) == Some(&0x80)
                && matches!(raw.get(i + 2), Some(0xA8 | 0xA9)) =>
            {
                let tail = if raw[i + 2] == 0xA8 {
                    "\\u2028"
                } else {
                    "\\u2029"
                };
                out.extend_from_slice(tail.as_bytes());
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    Ok(out)
}

/// A JSON response with `Content-Type: application/json`.
pub fn json_response<T: Serialize + ?Sized>(status: StatusCode, value: &T) -> Response {
    match encode_go_json(value) {
        Ok(body) => (
            status,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )],
            body,
        )
            .into_response(),
        Err(err) => {
            // Go ignored the encode error and sent a truncated body; there
            // is nothing useful to send, so say so.
            tracing::error!(error = %err, "encode response");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                [(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/json"),
                )],
                b"{\"error\":\"encode response\"}\n".to_vec(),
            )
                .into_response()
        }
    }
}

/// Decodes the first JSON value of `body`, ignoring anything after it, like
/// `json.NewDecoder(r.Body).Decode`. A JSON `null` yields the default value.
pub fn decode_body<T: DeserializeOwned + Default>(body: &[u8]) -> Result<T, ApiError> {
    let mut de = serde_json::Deserializer::from_slice(body);
    match Option::<T>::deserialize(&mut de) {
        Ok(value) => Ok(value.unwrap_or_default()),
        Err(_) => Err(ApiError::bad_request("invalid request body")),
    }
}

/// `serde(deserialize_with)` helper: JSON `null` leaves a plain field at its
/// default, as in Go.
pub fn nullable<'de, D, T>(de: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(de)?.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Default, Deserialize, PartialEq)]
    struct Req {
        #[serde(default, deserialize_with = "nullable")]
        name: String,
    }

    #[test]
    fn go_encoding_escapes_html_and_ends_with_newline() {
        let body = encode_go_json(&serde_json::json!({"a": "<b>&\u{2028}"})).unwrap();
        assert_eq!(
            String::from_utf8(body).unwrap(),
            "{\"a\":\"\\u003cb\\u003e\\u0026\\u2028\"}\n"
        );
    }

    #[test]
    fn decoder_is_lenient_like_go() {
        let cases: [(&str, Option<&str>); 6] = [
            (r#"{"name":"a"}"#, Some("a")),
            (r#"{"name":"a"} trailing garbage"#, Some("a")),
            (r#"{"name":null}"#, Some("")),
            (r#"{"other":1}"#, Some("")),
            ("null", Some("")),
            ("", None),
        ];
        for (input, want) in cases {
            let got = decode_body::<Req>(input.as_bytes()).ok().map(|r| r.name);
            assert_eq!(got.as_deref(), want, "{input:?}");
        }
        assert!(decode_body::<Req>(br#"{"name": 5}"#).is_err());
        assert!(decode_body::<Req>(b"{bad").is_err());
    }
}
