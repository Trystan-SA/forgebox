use sha2::{Digest, Sha256};

use crate::agent::Agent;
use crate::port::AgentHome;

const CLAUDE_PATH: &str = "/home/forge/.claude";
const CLAUDE_SIGN_IN: &str = "/home/forge/.claude/.credentials.json";

#[must_use]
pub fn agent_home(agent: Agent, user: &str) -> Option<AgentHome> {
    match agent {
        Agent::Copilot => None,
        Agent::Claude => Some(AgentHome {
            volume: format!("forgebox-{}-{}", agent.as_str(), digest(user)),
            path: CLAUDE_PATH.to_owned(),
        }),
    }
}

#[must_use]
pub fn sign_in_file(agent: Agent) -> Option<&'static str> {
    match agent {
        Agent::Copilot => None,
        Agent::Claude => Some(CLAUDE_SIGN_IN),
    }
}

fn digest(user: &str) -> String {
    Sha256::digest(user.as_bytes())
        .iter()
        .take(12)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sign_in_of_claude_is_a_file_in_its_volume() {
        let home = agent_home(Agent::Claude, "ana").unwrap();
        assert!(sign_in_file(Agent::Claude).unwrap().starts_with(&home.path));
        assert_eq!(sign_in_file(Agent::Copilot), None);
    }

    #[test]
    fn copilot_keeps_nothing_between_sessions() {
        assert_eq!(agent_home(Agent::Copilot, "ana"), None);
    }

    #[test]
    fn claude_keeps_its_sign_in_in_a_volume_of_the_person() {
        let home = agent_home(Agent::Claude, "ana").unwrap();
        assert_eq!(home.path, "/home/forge/.claude");
        assert!(home.volume.starts_with("forgebox-claude-"));
        assert_eq!(home.volume.len(), "forgebox-claude-".len() + 24);
        assert_eq!(home, agent_home(Agent::Claude, "ana").unwrap());
    }

    #[test]
    fn two_people_never_share_a_volume_whatever_their_names_look_like() {
        let names = ["ana", "Ana", "ana ", "a-na", "ana@x.io", "ana_x.io", ""];
        let volumes: std::collections::HashSet<_> = names
            .iter()
            .map(|name| agent_home(Agent::Claude, name).unwrap().volume)
            .collect();
        assert_eq!(volumes.len(), names.len());
    }

    #[test]
    fn a_volume_name_holds_only_what_docker_accepts() {
        let volume = agent_home(Agent::Claude, "ana/../x; rm -rf /")
            .unwrap()
            .volume;
        assert!(
            volume
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        );
    }
}
