use serde::Serialize;

use crate::kind::Kind;

pub const NAME_MAX: usize = 60;
pub const SHELL_MAX: usize = 1000;
pub const INSTRUCTION_MAX: usize = 4000;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CommandError {
    #[error("kind must be one of shell, copilot, claude")]
    Kind,
    #[error("text is required")]
    TextMissing,
    #[error("text is longer than {0} characters")]
    TextTooLong(usize),
    #[error("text holds a control character")]
    TextControl,
    #[error("name must be one line of at most 60 characters")]
    Name,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Command {
    name: String,
    kind: Kind,
    text: String,
}

impl Command {
    pub fn parse(name: &str, kind: &str, text: &str) -> Result<Self, CommandError> {
        let kind = kind.parse().map_err(|_| CommandError::Kind)?;
        let text = text_of(kind, text)?;
        let name = match name.trim() {
            "" => name_from(&text),
            given => name_of(given)?,
        };
        Ok(Self { name, kind, text })
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn kind(&self) -> Kind {
        self.kind
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    #[must_use]
    pub fn line(&self) -> String {
        let text = quoted(&self.text);
        match self.kind {
            Kind::Shell => {
                format!("printf '$ %s\\n' {text}; trap : INT; bash -lc {text}; exec bash -l")
            }
            Kind::Agent(agent) => {
                format!("trap : INT; {}; exec bash -l", agent.instructed(&text))
            }
        }
    }
}

fn text_of(kind: Kind, raw: &str) -> Result<String, CommandError> {
    let text = raw.trim();
    let max = match kind {
        Kind::Shell => SHELL_MAX,
        Kind::Agent(_) => INSTRUCTION_MAX,
    };
    if text.is_empty() {
        return Err(CommandError::TextMissing);
    }
    if text.chars().count() > max {
        return Err(CommandError::TextTooLong(max));
    }
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(CommandError::TextControl);
    }
    Ok(text.to_owned())
}

fn name_of(name: &str) -> Result<String, CommandError> {
    if name.chars().count() > NAME_MAX || name.chars().any(char::is_control) {
        return Err(CommandError::Name);
    }
    Ok(name.to_owned())
}

fn name_from(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default().replace('\t', " ");
    let cut: String = line.chars().take(NAME_MAX).collect();
    cut.trim().to_owned()
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::agent::Agent;

    #[rstest]
    #[case("Start", "shell", "npm run dev", Kind::Shell)]
    #[case("  Start  ", "shell", "  npm run dev\n", Kind::Shell)]
    #[case("Start", "claude", "npm run dev", Kind::Agent(Agent::Claude))]
    #[case("Start", "copilot", "npm run dev", Kind::Agent(Agent::Copilot))]
    fn a_command_keeps_its_rules(
        #[case] name: &str,
        #[case] kind: &str,
        #[case] text: &str,
        #[case] expected: Kind,
    ) {
        let command = Command::parse(name, kind, text).unwrap();
        assert_eq!(command.name(), "Start");
        assert_eq!(command.kind(), expected);
        assert_eq!(command.text(), "npm run dev");
    }

    #[rstest]
    #[case("", "shell", "npm run dev", "npm run dev")]
    #[case(" ", "shell", "npm install\nnpm run dev", "npm install")]
    #[case("", "claude", "Start the API  \n\nthen the app", "Start the API")]
    #[case("", "shell", "echo\ta", "echo a")]
    fn a_command_without_a_name_takes_the_first_line_of_its_text(
        #[case] name: &str,
        #[case] kind: &str,
        #[case] text: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(Command::parse(name, kind, text).unwrap().name(), expected);
    }

    #[test]
    fn a_name_taken_from_the_text_is_cut_to_60_characters() {
        let text = format!("{} {}", "é".repeat(59), "z".repeat(40));
        let command = Command::parse("", "claude", &text).unwrap();
        assert_eq!(command.name(), "é".repeat(59));
        let again = Command::parse(command.name(), "claude", &text).unwrap();
        assert_eq!(again, command);
    }

    #[rstest]
    #[case("a", "", "x", CommandError::Kind)]
    #[case("a", "bash", "x", CommandError::Kind)]
    #[case("a", "codex", "x", CommandError::Kind)]
    #[case("a", "shell", "", CommandError::TextMissing)]
    #[case("a", "shell", " \n\t ", CommandError::TextMissing)]
    #[case("a", "shell", "a\u{0}b", CommandError::TextControl)]
    #[case("a", "claude", "a\u{1b}[2Jb", CommandError::TextControl)]
    #[case("a", "claude", "a\rb", CommandError::TextControl)]
    #[case("a\nb", "shell", "x", CommandError::Name)]
    #[case("a\tb", "shell", "x", CommandError::Name)]
    #[case("a\u{7}b", "shell", "x", CommandError::Name)]
    fn what_breaks_a_rule_is_refused(
        #[case] name: &str,
        #[case] kind: &str,
        #[case] text: &str,
        #[case] expected: CommandError,
    ) {
        assert_eq!(Command::parse(name, kind, text), Err(expected));
    }

    #[rstest]
    #[case("shell", 1000)]
    #[case("claude", 4000)]
    #[case("copilot", 4000)]
    fn a_text_has_a_longest_length(#[case] kind: &str, #[case] max: usize) {
        assert!(Command::parse("a", kind, &"é".repeat(max)).is_ok());
        assert_eq!(
            Command::parse("a", kind, &"é".repeat(max + 1)),
            Err(CommandError::TextTooLong(max))
        );
    }

    #[test]
    fn a_name_has_a_longest_length() {
        assert!(Command::parse(&"é".repeat(60), "shell", "x").is_ok());
        assert_eq!(
            Command::parse(&"é".repeat(61), "shell", "x"),
            Err(CommandError::Name)
        );
    }

    #[test]
    fn a_refusal_says_the_rule() {
        assert_eq!(
            CommandError::TextTooLong(1000).to_string(),
            "text is longer than 1000 characters"
        );
        assert_eq!(
            CommandError::Name.to_string(),
            format!("name must be one line of at most {NAME_MAX} characters")
        );
    }

    #[rstest]
    #[case(
        "shell",
        "npm run dev",
        "printf '$ %s\\n' 'npm run dev'; trap : INT; bash -lc 'npm run dev'; exec bash -l"
    )]
    #[case("claude", "Start it", "trap : INT; claude -- 'Start it'; exec bash -l")]
    #[case(
        "copilot",
        "Start it",
        "trap : INT; copilot --interactive='Start it'; exec bash -l"
    )]
    #[case(
        "claude",
        "It's $HOME; `id`",
        "trap : INT; claude -- 'It'\\''s $HOME; `id`'; exec bash -l"
    )]
    fn the_line_of_each_kind(#[case] kind: &str, #[case] text: &str, #[case] expected: &str) {
        assert_eq!(Command::parse("a", kind, text).unwrap().line(), expected);
    }

    #[rstest]
    #[case("echo it's")]
    #[case("'; id; '")]
    #[case("a \"b\" $HOME `id` $(id) \\ & | > < * ? ~ !")]
    #[case("two\nlines")]
    #[case("-n")]
    #[case("''''")]
    fn bash_reads_the_text_back_as_it_was_written(#[case] text: &str) {
        for shell in ["sh", "bash"] {
            let out = std::process::Command::new(shell)
                .args(["-c", &format!("printf %s {}", quoted(text))])
                .output()
                .unwrap();
            assert_eq!(String::from_utf8(out.stdout).unwrap(), text, "{shell}");
        }
    }

    #[test]
    fn it_serializes_its_fields() {
        assert_eq!(
            serde_json::to_value(Command::parse("", "claude", "Start it").unwrap()).unwrap(),
            serde_json::json!({"name": "Start it", "kind": "claude", "text": "Start it"})
        );
    }
}
