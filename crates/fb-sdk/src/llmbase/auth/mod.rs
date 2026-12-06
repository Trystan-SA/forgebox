mod apikey;
mod oauth;
mod secretref;

pub use apikey::ApiKeyAuth;
pub use oauth::OAuthAuth;
pub use secretref::resolve_secret;

use reqwest::header::HeaderMap;

use crate::error::Result;

pub trait Auth: Send + Sync {
    fn apply(&self, headers: &mut HeaderMap) -> Result<()>;
}
