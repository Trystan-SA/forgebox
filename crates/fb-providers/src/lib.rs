//! LLM provider plugins: Anthropic (legacy, API key, subscription), OpenAI
//! and Ollama. Each provider implements [`fb_sdk::Plugin`] and
//! [`fb_sdk::ProviderPlugin`].

pub mod anthropic;
pub mod anthropic_api;
pub mod anthropic_subscription;
pub mod ollama;
pub mod openai;
mod util;
