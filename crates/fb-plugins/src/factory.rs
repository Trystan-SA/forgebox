//! Provider type keys: constructors and display labels.

use std::sync::Arc;

use fb_providers::{anthropic, anthropic_api, anthropic_subscription, ollama, openai};
use fb_sdk::ProviderPlugin;

use crate::Error;

/// Returns an unconfigured provider for a type key; the caller must `init` it.
pub fn new_provider(provider_type: &str) -> Result<Arc<dyn ProviderPlugin>, Error> {
    Ok(match provider_type {
        "anthropic" => Arc::new(anthropic::Provider::new()),
        "anthropic-api" => Arc::new(anthropic_api::Provider::new()),
        "anthropic-subscription" => Arc::new(anthropic_subscription::Provider::new()),
        "openai" => Arc::new(openai::Provider::new()),
        "ollama" => Arc::new(ollama::Provider::new()),
        _ => {
            return Err(Error::UnknownProvider {
                provider_type: provider_type.to_owned(),
            });
        }
    })
}

/// Returns the canonical display label of a provider type key, if known.
pub fn label_for_type(provider_type: &str) -> Option<&'static str> {
    match provider_type {
        "anthropic" => Some("Anthropic"),
        "anthropic-api" => Some("Anthropic (API)"),
        "anthropic-subscription" => Some("Anthropic (Subscription)"),
        "openai" => Some("OpenAI"),
        "ollama" => Some("Ollama"),
        _ => None,
    }
}
