//! Vendor-agnostic credential strategies and secret-reference resolution.

mod apikey;
mod oauth;
mod secretref;

pub use apikey::ApiKeyAuth;
pub use oauth::OAuthAuth;
pub use secretref::resolve_secret;

use reqwest::header::HeaderMap;

use crate::error::Result;

/// A credential-application strategy: mutates the outgoing headers with
/// whatever the vendor requires. Called per request, before send.
pub trait Auth: Send + Sync {
    /// Adds credentials to the headers, replacing any existing value.
    fn apply(&self, headers: &mut HeaderMap) -> Result<()>;
}
