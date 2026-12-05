//! Build metadata, set at compile time through environment variables.

const fn or_default(value: Option<&'static str>, default: &'static str) -> &'static str {
    match value {
        Some(v) => v,
        None => default,
    }
}

/// Version, from `FORGEBOX_VERSION` at build time (default `"dev"`).
pub const VERSION: &str = or_default(option_env!("FORGEBOX_VERSION"), "dev");

/// Commit hash, from `FORGEBOX_COMMIT` at build time (default `"unknown"`).
pub const COMMIT: &str = or_default(option_env!("FORGEBOX_COMMIT"), "unknown");

/// Build timestamp, from `FORGEBOX_BUILD_DATE` at build time (default `"unknown"`).
pub const BUILD_DATE: &str = or_default(option_env!("FORGEBOX_BUILD_DATE"), "unknown");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_are_non_empty() {
        assert!(!VERSION.is_empty());
        assert!(!COMMIT.is_empty());
        assert!(!BUILD_DATE.is_empty());
    }

    #[test]
    fn or_default_prefers_value() {
        assert_eq!(or_default(Some("1.2.3"), "dev"), "1.2.3");
        assert_eq!(or_default(None, "dev"), "dev");
    }
}
