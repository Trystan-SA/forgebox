use async_trait::async_trait;

use crate::error::Error;
use crate::port::Token;

pub const CLAUDE_TOKEN_VARIABLE: &str = "CLAUDE_CODE_OAUTH_TOKEN";

const TOKEN_PREFIX: &str = "sk-ant-oat01-";
const ADDRESS_START: &str = "\x1b]8;";

#[cfg_attr(feature = "mocks", mockall::automock)]
#[async_trait]
pub trait ClaudeTokens: Send + Sync {
    async fn token(&self, user_id: &str) -> Result<Option<Token>, Error>;
    async fn save(&self, user_id: &str, token: &Token) -> Result<(), Error>;
    async fn forget(&self, user_id: &str) -> Result<(), Error>;
}

fn in_token(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

#[must_use]
pub fn claude_token(pasted: &str) -> Option<Token> {
    let text: String = pasted.chars().filter(|c| !c.is_whitespace()).collect();
    let body = text.strip_prefix(TOKEN_PREFIX)?;
    (!body.is_empty() && body.chars().all(in_token)).then(|| Token::new(text))
}

#[must_use]
pub fn sign_in_address(output: &str) -> Option<String> {
    output.split(ADDRESS_START).skip(1).find_map(|link| {
        let (_, rest) = link.split_once(';')?;
        let end = rest.find(['\x07', '\x1b'])?;
        let address = &rest[..end];
        address.starts_with("https://").then(|| address.to_owned())
    })
}

#[must_use]
pub fn plain(output: &str) -> String {
    let mut text = String::with_capacity(output.len());
    let mut chars = output.chars();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            text.push(if c == '\r' { '\n' } else { c });
            continue;
        }
        match chars.next() {
            Some('[') => {
                chars.by_ref().find(|c| ('@'..='~').contains(c));
            }
            Some(']') => {
                chars.by_ref().find(|c| *c == '\x07' || *c == '\\');
            }
            _ => {}
        }
        text.push(' ');
    }
    text
}

#[must_use]
pub fn printed_token(output: &str) -> Option<Token> {
    let text = plain(output);
    let from = &text[text.find(TOKEN_PREFIX)?..];
    let end = from.find(|c| !in_token(c))?;
    claude_token(&from[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case("sk-ant-oat01-ab_C-9", Some("sk-ant-oat01-ab_C-9"))]
    #[case("  sk-ant-oat01-ab\n  cd \n", Some("sk-ant-oat01-abcd"))]
    #[case("sk-ant-api03-abc", None)]
    #[case("sk-ant-oat01-", None)]
    #[case("sk-ant-oat01-a;rm", None)]
    #[case("", None)]
    fn a_pasted_token_is_a_claude_token_or_nothing(
        #[case] pasted: &str,
        #[case] token: Option<&str>,
    ) {
        assert_eq!(claude_token(pasted).as_ref().map(Token::expose), token);
    }

    #[test]
    fn the_address_is_read_from_the_link_the_program_prints() {
        let output = "Use the url\x1b[35Gbelow\r\n\x1b]8;id=x;https://claude.ai/oauth/authorize?a=1\x07https://claude.ai\x1b]8;;\x07";
        assert_eq!(
            sign_in_address(output).as_deref(),
            Some("https://claude.ai/oauth/authorize?a=1")
        );
        assert_eq!(
            sign_in_address("\x1b]8;id=x;https://claude.ai/oauth/au"),
            None
        );
        assert_eq!(sign_in_address("Opening browser"), None);
    }

    #[rstest]
    #[case(
        "Your token:\r\n\x1b[1msk-ant-oat01-abc\x1b[0m\r\n",
        Some("sk-ant-oat01-abc")
    )]
    #[case("sk-ant-oat01-abc\x1b[20GStore it", Some("sk-ant-oat01-abc"))]
    #[case("Your token: sk-ant-oat01-ab", None)]
    #[case("OAuth error", None)]
    fn a_printed_token_is_read_once_it_is_whole(#[case] output: &str, #[case] token: Option<&str>) {
        assert_eq!(printed_token(output).as_ref().map(Token::expose), token);
    }
}
