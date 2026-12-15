use std::str::FromStr;

use serde::Serialize;

use crate::error::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    Copilot,
    Claude,
}

impl Agent {
    pub fn as_str(self) -> &'static str {
        match self {
            Agent::Copilot => "copilot",
            Agent::Claude => "claude",
        }
    }

    pub fn domains(self) -> &'static [&'static str] {
        match self {
            Agent::Copilot => &["api.github.com", "api.githubcopilot.com", "github.com"],
            Agent::Claude => &[
                "api.anthropic.com",
                "claude.ai",
                "console.anthropic.com",
                "platform.claude.com",
            ],
        }
    }

    pub fn token_variable(self) -> Option<&'static str> {
        match self {
            Agent::Copilot => Some("GH_TOKEN"),
            Agent::Claude => None,
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            Agent::Copilot => "copilot",
            Agent::Claude => "claude",
        }
    }

    pub fn terminal_command(self) -> String {
        format!("{}; exec bash -l", self.command())
    }

    pub(crate) fn instructed(self, quoted: &str) -> String {
        match self {
            Agent::Copilot => format!("{} --interactive={quoted}", self.command()),
            Agent::Claude => format!("{} -- {quoted}", self.command()),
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
            "claude" => Ok(Agent::Claude),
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
        assert_eq!(agent.token_variable(), Some("GH_TOKEN"));
        assert_eq!(agent.command(), "copilot");
        assert_eq!(agent.terminal_command(), "copilot; exec bash -l");
        assert_eq!(
            agent.domains(),
            ["api.github.com", "api.githubcopilot.com", "github.com"]
        );
    }

    #[test]
    fn claude_signs_in_itself_and_holds_no_token_here() {
        let agent: Agent = "claude".parse().unwrap();
        assert_eq!(agent, Agent::Claude);
        assert_eq!(agent.as_str(), "claude");
        assert_eq!(agent.command(), "claude");
        assert_eq!(agent.terminal_command(), "claude; exec bash -l");
        assert_eq!(agent.token_variable(), None);
        assert!(agent.domains().contains(&"claude.ai"));
        assert!(agent.domains().contains(&"api.anthropic.com"));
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
