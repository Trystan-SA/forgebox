//! `anthropic-beta` header values and helpers.

/// Fine-grained tool streaming beta.
pub const BETA_FINE_GRAINED_TOOL_STREAMING: &str = "fine-grained-tool-streaming-2025-05-14";
/// Interleaved thinking beta.
pub const BETA_INTERLEAVED_THINKING: &str = "interleaved-thinking-2025-05-14";
/// Claude Code beta.
pub const BETA_CLAUDE_CODE: &str = "claude-code-20250219";
/// OAuth beta.
pub const BETA_OAUTH: &str = "oauth-2025-04-20";
/// 1M-token context beta.
pub const BETA_CONTEXT_1M: &str = "context-1m-2025-08-07";

/// Default beta set sent with API-key auth.
pub const API_KEY_BETAS: &[&str] = &[BETA_FINE_GRAINED_TOOL_STREAMING, BETA_INTERLEAVED_THINKING];

/// Beta set sent with OAuth/subscription auth.
pub const OAUTH_BETAS: &[&str] = &[
    BETA_CLAUDE_CODE,
    BETA_OAUTH,
    BETA_FINE_GRAINED_TOOL_STREAMING,
    BETA_INTERLEAVED_THINKING,
];

/// Deduplicated, `", "`-joined header value built from an existing
/// `anthropic-beta` value and additions. Values are trimmed, blanks dropped,
/// first occurrence wins.
pub fn merge_beta_header(existing: &str, add: &[&str]) -> String {
    let mut out: Vec<&str> = Vec::new();
    for v in existing.split(',').chain(add.iter().copied()) {
        let v = v.trim();
        if !v.is_empty() && !out.contains(&v) {
            out.push(v);
        }
    }
    out.join(", ")
}

/// Header value with the `drop` values stripped; trimmed and blank-free like
/// [`merge_beta_header`] but without deduplication.
pub fn remove_betas(existing: &str, drop: &[&str]) -> String {
    existing
        .split(',')
        .map(str::trim)
        .filter(|v| !v.is_empty() && !drop.contains(v))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(s: &str) -> Vec<String> {
        if s.is_empty() {
            return Vec::new();
        }
        s.split(',').map(|p| p.trim().to_owned()).collect()
    }

    #[test]
    fn merge() {
        let cases: [(&str, &str, &[&str], &[&str]); 4] = [
            ("empty existing", "", &["a", "b"], &["a", "b"]),
            ("existing only", "x", &[], &["x"]),
            ("dedup", "a, b", &["b", "c"], &["a", "b", "c"]),
            ("trim spaces", " a , b ", &["c"], &["a", "b", "c"]),
        ];
        for (name, existing, add, want) in cases {
            let mut got = parts(&merge_beta_header(existing, add));
            got.sort();
            let mut want: Vec<String> = want.iter().map(|s| (*s).to_owned()).collect();
            want.sort();
            assert_eq!(got, want, "{name}");
        }
    }

    #[test]
    fn merge_keeps_insertion_order_and_separator() {
        assert_eq!(merge_beta_header("a", &["b", "a"]), "a, b");
    }

    #[test]
    fn remove() {
        let cases: [(&str, &str, &[&str], &[&str]); 4] = [
            ("empty", "", &["a"], &[]),
            ("no match", "a, b", &["c"], &["a", "b"]),
            ("single match", "a, b, c", &["b"], &["a", "c"]),
            ("trim and dedup-like", " a , b , a ", &["a"], &["b"]),
        ];
        for (name, existing, drop, want) in cases {
            assert_eq!(parts(&remove_betas(existing, drop)), want, "{name}");
        }
    }
}
