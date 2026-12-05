use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};

use super::Auth;
use crate::error::{Error, Result};

/// Injects an OAuth bearer token via `Authorization: Bearer <token>`. An
/// optional prefix asserts the token shape (e.g. `sk-ant-oat`) in `validate`.
#[derive(Debug, Clone)]
pub struct OAuthAuth {
    token: String,
    prefix: String,
}

impl OAuthAuth {
    /// An empty prefix disables prefix validation.
    pub fn new(token: impl Into<String>, prefix: impl Into<String>) -> Self {
        Self {
            token: token.into(),
            prefix: prefix.into(),
        }
    }

    /// Checks the token is non-empty and starts with the prefix, if set.
    pub fn validate(&self) -> Result<()> {
        if self.token.is_empty() {
            return Err(Error::Credential("oauth token is empty".into()));
        }
        if !self.prefix.is_empty() && !self.token.starts_with(&self.prefix) {
            return Err(Error::Credential(format!(
                "oauth token must start with {:?}",
                self.prefix
            )));
        }
        Ok(())
    }
}

impl Auth for OAuthAuth {
    fn apply(&self, headers: &mut HeaderMap) -> Result<()> {
        let value = HeaderValue::from_str(&format!("Bearer {}", self.token))
            .map_err(|e| Error::Credential(format!("invalid oauth token: {e}")))?;
        headers.insert(AUTHORIZATION, value);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate() {
        let cases = [
            ("valid prefix", "sk-ant-oat01-abc", "sk-ant-oat", false),
            ("empty prefix accepted", "anything", "", false),
            ("missing prefix", "sk-ant-api-abc", "sk-ant-oat", true),
            ("empty token", "", "sk-ant-oat", true),
        ];
        for (name, token, prefix, want_err) in cases {
            let got = OAuthAuth::new(token, prefix).validate();
            assert_eq!(got.is_err(), want_err, "{name}");
        }
    }

    #[test]
    fn apply() {
        let mut headers = HeaderMap::new();
        OAuthAuth::new("sk-ant-oat01-xyz", "sk-ant-oat")
            .apply(&mut headers)
            .unwrap();
        assert_eq!(
            headers.get("Authorization").unwrap(),
            "Bearer sk-ant-oat01-xyz"
        );
    }
}
