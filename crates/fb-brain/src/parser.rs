//! Extraction of `[[links]]` and `#hashtags` from markdown.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

#[allow(clippy::expect_used)]
static LINK_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\[([^\]]+)\]\]").expect("static pattern"));

// Go's `\s` is ASCII-only; spelled out so the Unicode-aware `regex` `\s` is not used.
#[allow(clippy::expect_used)]
static HASHTAG_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[\t\n\f\r ])#([a-zA-Z0-9_-]+)").expect("static pattern"));

/// Finds all `[[link]]` references. Returns deduplicated, trimmed titles in
/// order of first appearance.
pub fn extract_links(content: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut links = Vec::new();
    for caps in LINK_PATTERN.captures_iter(content) {
        let title = caps[1].trim();
        if !title.is_empty() && seen.insert(title.to_owned()) {
            links.push(title.to_owned());
        }
    }
    links
}

/// Finds all `#hashtag` references. Returns deduplicated, lowercase tags in
/// order of first appearance. Anchors such as `[text](#heading)` are ignored.
pub fn extract_hashtags(content: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut tags = Vec::new();
    for caps in HASHTAG_PATTERN.captures_iter(content) {
        let tag = caps[1].to_lowercase();
        if seen.insert(tag.clone()) {
            tags.push(tag);
        }
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn extract_links_cases() {
        let cases = [
            (
                "single link",
                "See [[Project Setup]] for details.",
                strs(&["Project Setup"]),
            ),
            (
                "multiple links",
                "Check [[Auth Guide]] and [[API Design]].",
                strs(&["Auth Guide", "API Design"]),
            ),
            ("no links", "Plain markdown with no links.", vec![]),
            (
                "link at start",
                "[[Quick Start]] is the first step.",
                strs(&["Quick Start"]),
            ),
            (
                "duplicate links deduplicated",
                "See [[Auth]] and also [[Auth]] again.",
                strs(&["Auth"]),
            ),
            (
                "blank link skipped, spaces trimmed",
                "[[  ]] [[ A ]] [[A]]",
                strs(&["A"]),
            ),
        ];
        for (name, content, want) in cases {
            assert_eq!(extract_links(content), want, "{name}");
        }
    }

    #[test]
    fn extract_hashtags_cases() {
        let cases = [
            (
                "single tag",
                "This is about #deployment.",
                strs(&["deployment"]),
            ),
            (
                "multiple tags",
                "#auth and #security are related.",
                strs(&["auth", "security"]),
            ),
            (
                "tag at line start",
                "#setup\nSome content.",
                strs(&["setup"]),
            ),
            ("no tags", "Plain markdown content.", vec![]),
            (
                "normalizes to lowercase",
                "About #DevOps and #CI-CD.",
                strs(&["devops", "ci-cd"]),
            ),
            (
                "ignores anchors in links",
                "See [link](#heading) for info.",
                vec![],
            ),
            (
                "duplicates deduplicated",
                "#auth and #auth again.",
                strs(&["auth"]),
            ),
            ("non-ascii space does not start a tag", "a\u{a0}#x", vec![]),
            (
                "hash only at text start, not each line",
                "x\n#a\n#b",
                strs(&["a", "b"]),
            ),
        ];
        for (name, content, want) in cases {
            assert_eq!(extract_hashtags(content), want, "{name}");
        }
    }

    #[test]
    fn metadata_of_a_guide() {
        let content =
            "# Deployment Guide\n\nSee [[Auth Setup]] for auth. #deployment #infrastructure";
        assert_eq!(extract_links(content), strs(&["Auth Setup"]));
        assert_eq!(
            extract_hashtags(content),
            strs(&["deployment", "infrastructure"])
        );
    }
}
