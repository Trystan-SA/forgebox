pub const BETA_FINE_GRAINED_TOOL_STREAMING: &str = "fine-grained-tool-streaming-2025-05-14";
pub const BETA_INTERLEAVED_THINKING: &str = "interleaved-thinking-2025-05-14";

pub const API_KEY_BETAS: &[&str] = &[BETA_FINE_GRAINED_TOOL_STREAMING, BETA_INTERLEAVED_THINKING];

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
}
