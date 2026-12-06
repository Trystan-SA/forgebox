use serde_json::error::Category;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("build the GitHub client")]
    Build(#[source] reqwest::Error),
    #[error("GitHub did not accept this code")]
    CodeRefused,
    #[error("GitHub refused the sign-in")]
    Device,
    #[error("GitHub answered {status} to {call}")]
    Status { call: &'static str, status: u16 },
    #[error("reach GitHub to {call}")]
    Transport {
        call: &'static str,
        #[source]
        source: reqwest::Error,
    },
    #[error("GitHub answer to {call} not understood ({category:?})")]
    Decode {
        call: &'static str,
        category: Category,
    },
    #[error("GitHub gave more than {pages} pages to {call}")]
    Endless { call: &'static str, pages: usize },
    #[error("the app's private key is not an RSA key in PEM: {reason}")]
    Key { reason: String },
    #[error("sign the app token: {reason}")]
    Sign { reason: String },
}
