use std::str::FromStr;

use serde::Serialize;

use crate::error::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    Copilot,
}

impl Agent {
    pub fn as_str(self) -> &'static str {
        match self {
            Agent::Copilot => "copilot",
        }
    }

    pub fn domains(self) -> &'static [&'static str] {
        match self {
            Agent::Copilot => &["api.github.com", "api.githubcopilot.com", "github.com"],
        }
    }

    pub fn token_variable(self) -> &'static str {
        match self {
            Agent::Copilot => "GH_TOKEN",
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            Agent::Copilot => "copilot",
        }
    }
}

impl std::fmt::Display for Agent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Agent {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Error> {
        match s {
            "copilot" => Ok(Agent::Copilot),
            other => Err(Error::UnknownAgent(other.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[test]
    fn it_displays_its_name() {
        assert_eq!(Agent::Copilot.to_string(), "copilot");
    }

    #[test]
    fn serializes_by_name() {
        assert_eq!(serde_json::to_value(Agent::Copilot).unwrap(), "copilot");
    }

    #[test]
    fn copilot_is_parsed_and_described() {
        let agent: Agent = "copilot".parse().unwrap();
        assert_eq!(agent, Agent::Copilot);
        assert_eq!(agent.as_str(), "copilot");
        assert_eq!(agent.token_variable(), "GH_TOKEN");
        assert_eq!(agent.command(), "copilot");
        assert_eq!(
            agent.domains(),
            ["api.github.com", "api.githubcopilot.com", "github.com"]
        );
    }

    #[rstest]
    #[case("")]
    #[case("codex")]
    #[case("antigravity")]
    #[case("Copilot")]
    fn other_names_are_refused(#[case] name: &str) {
        assert_eq!(name.parse::<Agent>(), Err(Error::UnknownAgent(name.into())));
    }
}
