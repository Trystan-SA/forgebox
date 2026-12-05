use reqwest::header::{HeaderMap, HeaderName, HeaderValue};

use super::Auth;
use crate::error::{Error, Result};

/// Injects a single header carrying an API key (Anthropic `x-api-key`,
/// OpenAI `Authorization: Bearer`, Google `x-goog-api-key`, ...).
#[derive(Debug, Clone)]
pub struct ApiKeyAuth {
    header: String,
    value: String,
}

impl ApiKeyAuth {
    /// Sets `header` to `value` on every `apply`.
    pub fn new(header: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            header: header.into(),
            value: value.into(),
        }
    }
}

impl Auth for ApiKeyAuth {
    fn apply(&self, headers: &mut HeaderMap) -> Result<()> {
        let name = HeaderName::from_bytes(self.header.as_bytes()).map_err(|e| {
            Error::Credential(format!("invalid auth header name {:?}: {e}", self.header))
        })?;
        let value = HeaderValue::from_str(&self.value)
            .map_err(|e| Error::Credential(format!("invalid auth header value: {e}")))?;
        headers.insert(name, value);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply() {
        let cases = [
            ("x-api-key", "x-api-key", "sk-ant-api-abc", "sk-ant-api-abc"),
            (
                "authorization bearer",
                "Authorization",
                "Bearer xyz",
                "Bearer xyz",
            ),
        ];
        for (name, header, value, want) in cases {
            let mut headers = HeaderMap::new();
            ApiKeyAuth::new(header, value).apply(&mut headers).unwrap();
            assert_eq!(headers.get(header).unwrap(), want, "{name}");
        }
    }

    #[test]
    fn apply_replaces_existing_value() {
        let mut headers = HeaderMap::new();
        headers.insert("x-api-key", HeaderValue::from_static("old"));
        ApiKeyAuth::new("x-api-key", "new")
            .apply(&mut headers)
            .unwrap();
        assert_eq!(headers.get_all("x-api-key").iter().count(), 1);
        assert_eq!(headers.get("x-api-key").unwrap(), "new");
    }

    #[test]
    fn apply_rejects_invalid_header() {
        let mut headers = HeaderMap::new();
        assert!(
            ApiKeyAuth::new("x-api-key", "bad\nvalue")
                .apply(&mut headers)
                .is_err()
        );
    }
}
