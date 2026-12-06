use std::error::Error as StdError;

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, message)
    }

    pub fn invalid_token() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "invalid token")
    }

    pub fn internal(what: impl Into<String>, err: &dyn StdError) -> Self {
        let (what, cause) = (what.into(), cause(err));
        tracing::error!(error = %cause, "{what}");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("{what}: {cause}"),
        )
    }

    pub fn bad_gateway(what: impl Into<String>, err: &dyn StdError) -> Self {
        let (what, cause) = (what.into(), cause(err));
        tracing::warn!(error = %cause, "{what}");
        Self::new(StatusCode::BAD_GATEWAY, format!("{what}: {cause}"))
    }

    pub fn from_lookup(err: &fb_sdk::Error, not_found: &str, what: &str) -> Self {
        if matches!(err, fb_sdk::Error::NotFound(_)) {
            Self::new(StatusCode::NOT_FOUND, not_found)
        } else {
            Self::internal(what, err)
        }
    }
}

pub fn cause(err: &dyn StdError) -> String {
    let mut text = err.to_string();
    let mut next = err.source();
    while let Some(source) = next {
        let part = source.to_string();
        if !part.is_empty() && !text.contains(&part) {
            text.push_str(": ");
            text.push_str(&part);
        }
        next = source.source();
    }
    text
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        json_response(self.status, &serde_json::json!({ "error": self.message }))
    }
}

pub type ApiResult = Result<Response, ApiError>;

pub fn encode_go_json<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, serde_json::Error> {
    let mut out = marshal_go_json(value)?;
    out.push(b'\n');
    Ok(out)
}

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
            tracing::error!(error = %err, "encode response");
            let body = serde_json::json!({ "error": format!("encode response: {err}") });
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                [(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/json"),
                )],
                format!("{body}\n"),
            )
                .into_response()
        }
    }
}

pub fn decode_body<T: DeserializeOwned + Default>(body: &[u8]) -> Result<T, ApiError> {
    let mut de = serde_json::Deserializer::from_slice(body);
    match Option::<T>::deserialize(&mut de) {
        Ok(value) => Ok(value.unwrap_or_default()),
        Err(err) => Err(ApiError::bad_request(format!(
            "invalid request body: {err}"
        ))),
    }
}

pub fn nullable<'de, D, T>(de: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(de)?.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use std::io;

    use http_body_util::BodyExt;
    use rstest::rstest;
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("list apps")]
    struct Bare(#[source] io::Error);

    #[derive(Debug, thiserror::Error)]
    #[error("list apps: {0}")]
    struct Repeating(#[source] io::Error);

    #[derive(Debug, thiserror::Error)]
    #[error("open the connection")]
    struct Nested(#[source] Bare);

    struct Unencodable;

    impl Serialize for Unencodable {
        fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("a map key is not a string"))
        }
    }

    fn timed_out() -> io::Error {
        io::Error::other("pool timed out")
    }

    #[rstest]
    #[case::alone(Box::new(timed_out()), "pool timed out")]
    #[case::source_appended(Box::new(Bare(timed_out())), "list apps: pool timed out")]
    #[case::source_not_repeated(Box::new(Repeating(timed_out())), "list apps: pool timed out")]
    #[case::whole_chain(
        Box::new(Nested(Bare(timed_out()))),
        "open the connection: list apps: pool timed out"
    )]
    fn a_cause_names_every_error_of_the_chain_once(
        #[case] err: Box<dyn StdError>,
        #[case] want: &str,
    ) {
        assert_eq!(cause(err.as_ref()), want);
    }

    #[rstest]
    #[case::internal(
        ApiError::internal("failed to list apps", &Bare(timed_out())),
        StatusCode::INTERNAL_SERVER_ERROR,
        "failed to list apps: list apps: pool timed out"
    )]
    #[case::bad_gateway(
        ApiError::bad_gateway("GitHub request failed", &timed_out()),
        StatusCode::BAD_GATEWAY,
        "GitHub request failed: pool timed out"
    )]
    #[case::lookup_missing(
        ApiError::from_lookup(&fb_sdk::Error::NotFound("app".into()), "app not found", "failed to get app"),
        StatusCode::NOT_FOUND,
        "app not found"
    )]
    #[case::lookup_failing(
        ApiError::from_lookup(&fb_sdk::Error::other("database is down"), "app not found", "failed to get app"),
        StatusCode::INTERNAL_SERVER_ERROR,
        "failed to get app: database is down"
    )]
    fn a_server_error_says_what_failed_and_why(
        #[case] err: ApiError,
        #[case] status: StatusCode,
        #[case] message: &str,
    ) {
        assert_eq!(err, ApiError::new(status, message));
    }

    #[rstest]
    #[case::malformed("{bad", "key must be a string")]
    #[case::empty("", "EOF while parsing a value")]
    #[case::wrong_type(r#"{"name": 5}"#, "invalid type: integer `5`, expected a string")]
    fn a_body_that_cannot_be_decoded_names_the_reason(#[case] body: &str, #[case] reason: &str) {
        let err = decode_body::<Req>(body.as_bytes()).unwrap_err();
        assert_eq!(err.status, StatusCode::BAD_REQUEST);
        assert!(
            err.message.starts_with("invalid request body: "),
            "{}",
            err.message
        );
        assert!(err.message.contains(reason), "{}", err.message);
    }

    #[tokio::test]
    async fn an_answer_that_cannot_be_encoded_says_why() {
        let response = json_response(StatusCode::OK, &Unencodable);
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            body,
            "{\"error\":\"encode response: a map key is not a string\"}\n"
        );
    }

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
