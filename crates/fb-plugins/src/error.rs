#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("provider {name:?} not found")]
    ProviderNotFound { name: String },
    #[error("unknown built-in provider {provider_type:?}")]
    UnknownProvider { provider_type: String },
    #[error("name {name:?} already registered")]
    AlreadyRegistered { name: String },
    #[error("decrypt config: {0}")]
    DecryptConfig(#[source] fb_crypto::Error),
    #[error("parse config: {reason}")]
    ParseConfig { reason: String },
    #[error("init: {0}")]
    Init(#[source] fb_sdk::Error),
    #[error("init provider {name}: {source}")]
    InitProvider {
        name: String,
        #[source]
        source: fb_sdk::Error,
    },
    #[error("list providers: {0}")]
    ListProviders(#[source] fb_sdk::Error),
}
