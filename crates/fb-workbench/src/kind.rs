use std::str::FromStr;
use std::time::Duration;

use serde::Serialize;

use crate::agent::Agent;
use crate::error::Error;

pub const QUIET: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Shell,
    Agent(Agent),
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Shell => "shell",
            Kind::Agent(agent) => agent.as_str(),
        }
    }

    pub fn command(self) -> String {
        match self {
            Kind::Shell => "bash -l".to_owned(),
            Kind::Agent(agent) => agent.terminal_command(),
        }
    }

    pub fn agent(self) -> Option<Agent> {
        match self {
            Kind::Shell => None,
            Kind::Agent(agent) => Some(agent),
        }
    }
}

impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Kind {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Error> {
        match s {
            "shell" => Ok(Kind::Shell),
            other => other.parse().map(Kind::Agent),
        }
    }
}

impl Serialize for Kind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Activity {
    Working,
    Waiting,
}

impl Activity {
    #[must_use]
    pub fn of(since_output: Option<Duration>) -> Self {
        match since_output {
            Some(idle) if idle < QUIET => Activity::Working,
            _ => Activity::Waiting,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case("shell", Kind::Shell)]
    #[case("copilot", Kind::Agent(Agent::Copilot))]
    #[case("claude", Kind::Agent(Agent::Claude))]
    fn a_kind_is_parsed_and_named_the_same(#[case] text: &str, #[case] kind: Kind) {
        assert_eq!(text.parse::<Kind>().unwrap(), kind);
        assert_eq!(kind.as_str(), text);
        assert_eq!(kind.to_string(), text);
    }

    #[rstest]
    #[case("")]
    #[case("bash")]
    #[case("Shell")]
    fn an_unknown_kind_is_refused(#[case] text: &str) {
        assert!(text.parse::<Kind>().is_err());
    }

    #[test]
    fn a_shell_runs_bash_and_an_agent_runs_its_cli_then_bash() {
        assert_eq!(Kind::Shell.command(), "bash -l");
        assert_eq!(
            Kind::Agent(Agent::Copilot).command(),
            "copilot; exec bash -l"
        );
        assert_eq!(Kind::Shell.agent(), None);
        assert_eq!(Kind::Agent(Agent::Copilot).agent(), Some(Agent::Copilot));
    }

    #[rstest]
    #[case(None, Activity::Waiting)]
    #[case(Some(Duration::ZERO), Activity::Working)]
    #[case(Some(Duration::from_millis(1999)), Activity::Working)]
    #[case(Some(Duration::from_secs(2)), Activity::Waiting)]
    #[case(Some(Duration::from_secs(60)), Activity::Waiting)]
    fn a_terminal_is_working_while_it_printed_less_than_two_seconds_ago(
        #[case] since_output: Option<Duration>,
        #[case] expected: Activity,
    ) {
        assert_eq!(Activity::of(since_output), expected);
    }
}
