//! Shared Anthropic model catalog.

use fb_sdk::Model;

/// Anthropic model catalog, most powerful first (spec 3.3.3). Shared by the
/// API-key and subscription providers.
pub fn models() -> Vec<Model> {
    let m = |id: &str, name: &str, max_out: i64| Model {
        id: id.into(),
        name: name.into(),
        max_input_tokens: 200_000,
        max_output_tokens: max_out,
        supports_tools: true,
        supports_vision: true,
    };
    vec![
        m("claude-opus-4-7", "Claude Opus 4.7", 16384),
        m("claude-sonnet-4-6", "Claude Sonnet 4.6", 16384),
        m("claude-haiku-4-5-20251001", "Claude Haiku 4.5", 8192),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_order_and_limits() {
        let got: Vec<(String, i64)> = models()
            .into_iter()
            .map(|m| (m.id, m.max_output_tokens))
            .collect();
        assert_eq!(
            got,
            [
                ("claude-opus-4-7".to_owned(), 16384),
                ("claude-sonnet-4-6".to_owned(), 16384),
                ("claude-haiku-4-5-20251001".to_owned(), 8192),
            ]
        );
        assert!(
            models()
                .iter()
                .all(|m| m.supports_tools && m.supports_vision)
        );
    }
}
