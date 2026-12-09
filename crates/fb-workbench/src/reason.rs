const LINES: usize = 20;

pub const SANDBOX_STOPPED: &str = "the sandbox stopped: start the worker again";

pub fn reason(output: &str, secrets: &[&str]) -> String {
    let cleaned = secrets
        .iter()
        .filter(|secret| !secret.is_empty())
        .fold(output.to_string(), |text, secret| {
            text.replace(secret, "***")
        });
    let lines: Vec<&str> = cleaned.trim_end().lines().collect();
    lines[lines.len().saturating_sub(LINES)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_twenty_lines() {
        let output = (1..=30)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let got = reason(&output, &[]);
        assert_eq!(got.lines().count(), 20);
        assert!(got.starts_with("line 11"));
        assert!(got.ends_with("line 30"));
    }

    #[test]
    fn short_output_is_kept_whole() {
        assert_eq!(reason("a\nb", &[]), "a\nb");
    }

    #[test]
    fn secrets_are_removed_everywhere() {
        let got = reason(
            "clone https://ghs_abc@github.com\nGH_TOKEN=gho_xyz ghs_abc",
            &["ghs_abc", "gho_xyz"],
        );
        assert!(!got.contains("ghs_abc"));
        assert!(!got.contains("gho_xyz"));
        assert!(got.contains("***"));
    }

    #[test]
    fn empty_secret_removes_nothing() {
        assert_eq!(reason("abc", &[""]), "abc");
    }

    #[test]
    fn trailing_blank_lines_are_dropped() {
        assert_eq!(reason("a\nb\n\n\n", &[]), "a\nb");
    }
}
