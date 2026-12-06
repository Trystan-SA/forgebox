use std::sync::Arc;

use fb_providers::{anthropic_api, ollama, openai};
use fb_sdk::ProviderPlugin;

use crate::Error;

pub fn new_provider(provider_type: &str) -> Result<Arc<dyn ProviderPlugin>, Error> {
    Ok(match provider_type {
        "anthropic-api" => Arc::new(anthropic_api::Provider::new()),
        "openai" => Arc::new(openai::Provider::new()),
        "ollama" => Arc::new(ollama::Provider::new()),
        _ => {
            return Err(Error::UnknownProvider {
                provider_type: provider_type.to_owned(),
            });
        }
    })
}

pub fn label_for_type(provider_type: &str) -> Option<&'static str> {
    match provider_type {
        "anthropic-api" => Some("Anthropic (API)"),
        "openai" => Some("OpenAI"),
        "ollama" => Some("Ollama"),
        _ => None,
    }
}
