use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use crate::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Host,
    Firecracker,
}

impl FromStr for Mode {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self, Error> {
        match value {
            "" | "host" => Ok(Self::Host),
            "firecracker" => Ok(Self::Firecracker),
            other => Err(Error::UnknownMode(other.to_owned())),
        }
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Host => "host",
            Self::Firecracker => "firecracker",
        })
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct AllocRequest {
    pub memory_mb: Option<u32>,
    pub vcpus: Option<u32>,
    pub timeout: Option<Duration>,
    pub network_access: bool,
    pub control_plane_access: bool,
    pub env: BTreeMap<String, String>,
}

impl fmt::Debug for AllocRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AllocRequest")
            .field("memory_mb", &self.memory_mb)
            .field("vcpus", &self.vcpus)
            .field("timeout", &self.timeout)
            .field("network_access", &self.network_access)
            .field("control_plane_access", &self.control_plane_access)
            .field("env", &self.env.keys().collect::<Vec<_>>())
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecResult {
    pub content: String,
    pub is_error: bool,
    pub duration_ms: u64,
}

impl ExecResult {
    #[must_use]
    pub fn ok(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: false,
            duration_ms: 0,
        }
    }

    #[must_use]
    pub fn error(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: true,
            duration_ms: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case("", Mode::Host)]
    #[case("host", Mode::Host)]
    #[case("firecracker", Mode::Firecracker)]
    fn a_mode_is_parsed(#[case] text: &str, #[case] expected: Mode) {
        assert_eq!(text.parse::<Mode>().unwrap(), expected);
    }

    #[rstest]
    #[case("bogus")]
    #[case("Host")]
    #[case("docker")]
    fn any_other_mode_is_refused(#[case] text: &str) {
        assert!(matches!(
            text.parse::<Mode>(),
            Err(Error::UnknownMode(found)) if found == text
        ));
    }

    #[rstest]
    #[case(Mode::Host, "host")]
    #[case(Mode::Firecracker, "firecracker")]
    fn a_mode_is_written_as_it_is_parsed(#[case] mode: Mode, #[case] text: &str) {
        assert_eq!(mode.to_string(), text);
        assert_eq!(text.parse::<Mode>().unwrap(), mode);
    }

    #[test]
    fn the_debug_of_a_request_shows_the_names_of_env_and_never_its_values() {
        let request = AllocRequest {
            env: BTreeMap::from([("GH_TOKEN".to_owned(), "gho_secret".to_owned())]),
            ..AllocRequest::default()
        };
        let shown = format!("{request:?}");
        assert!(shown.contains("GH_TOKEN"), "{shown}");
        assert!(!shown.contains("gho_secret"), "{shown}");
    }

    #[test]
    fn a_result_built_as_an_error_says_so() {
        assert!(ExecResult::error("x").is_error);
        assert!(!ExecResult::ok("x").is_error);
    }
}
