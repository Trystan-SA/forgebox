//! Registry errors.

/// Errors returned by the plugin registry.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// No provider is registered under this name.
    #[error("provider {name:?} not found")]
    ProviderNotFound {
        /// Requested registry key.
        name: String,
    },
    /// The provider type key has no factory.
    #[error("unknown built-in provider {provider_type:?}")]
    UnknownProvider {
        /// Requested type key.
        provider_type: String,
    },
    /// A stored provider's display name is already a registry key.
    #[error("name {name:?} already registered")]
    AlreadyRegistered {
        /// The clashing name.
        name: String,
    },
    /// The stored config could not be decrypted.
    #[error("decrypt config: {0}")]
    DecryptConfig(#[source] fb_crypto::Error),
    /// The decrypted config is not a JSON object.
    #[error("parse config: {0}")]
    ParseConfig(#[source] serde_json::Error),
    /// `init` of a stored provider failed.
    #[error("init: {0}")]
    Init(#[source] fb_sdk::Error),
    /// `init` of a config-file provider failed.
    #[error("init provider {name}: {source}")]
    InitProvider {
        /// Provider name from the config file.
        name: String,
        /// Underlying error.
        #[source]
        source: fb_sdk::Error,
    },
    /// The provider store could not be listed.
    #[error("list providers: {0}")]
    ListProviders(#[source] fb_sdk::Error),
}
