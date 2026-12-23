use async_trait::async_trait;
use fb_github::{Client, PullRequest, Secret, repository_of};
use fb_vm::GitCheckout;
use fb_workbench::{Error, Proposal, Publisher, Token};

pub struct GitHubPublisher {
    pub git: GitCheckout,
    pub github: Result<Client, String>,
}

impl Default for GitHubPublisher {
    fn default() -> Self {
        Self {
            git: GitCheckout::default(),
            github: Client::new(fb_github::API).map_err(|err| err.to_string()),
        }
    }
}

fn explained(err: &fb_github::Error) -> String {
    let mut text = err.to_string();
    let mut cause = std::error::Error::source(err);
    while let Some(next) = cause {
        text.push_str(&format!(": {next}"));
        cause = next.source();
    }
    if matches!(
        err,
        fb_github::Error::Status {
            status: 403 | 404,
            ..
        }
    ) {
        text.push_str(
            ". The GitHub app needs write access to the pull requests of this repository",
        );
    }
    text
}

#[async_trait]
impl Publisher for GitHubPublisher {
    async fn publish(&self, proposal: &Proposal, token: &Token) -> Result<String, Error> {
        let repository = repository_of(&proposal.repository).ok_or_else(|| {
            Error::Backend(format!(
                "pull requests are opened on github.com repositories only, not {}",
                proposal.repository
            ))
        })?;
        let github = self
            .github
            .as_ref()
            .map_err(|why| Error::Backend(why.clone()))?;
        let base = self
            .git
            .push(
                &proposal.repository,
                token,
                &proposal.branch,
                &proposal.title,
                &proposal.changes,
            )
            .await?;
        let pull = PullRequest {
            head: &proposal.branch,
            base: &base,
            title: &proposal.title,
            body: &proposal.body,
        };
        github
            .open_pull_request(&Secret::new(token.expose()), repository, &pull)
            .await
            .map_err(|err| {
                Error::Backend(format!(
                    "the branch {} was pushed, but no pull request was opened: {}",
                    proposal.branch,
                    explained(&err)
                ))
            })
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[tokio::test]
    async fn a_repository_outside_github_is_refused_before_any_push() {
        let proposal = Proposal {
            repository: "https://git.example.com/acme/shop.git".into(),
            branch: "forgebox/x".into(),
            title: "T".into(),
            body: String::new(),
            changes: String::new(),
        };
        let err = GitHubPublisher::default()
            .publish(&proposal, &Token::new("tok"))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("github.com repositories only"));
    }

    #[rstest]
    #[case(403, true)]
    #[case(422, false)]
    fn a_refusal_of_access_says_what_the_app_needs(#[case] status: u16, #[case] hinted: bool) {
        let err = fb_github::Error::Status {
            call: "open a pull request",
            status,
        };
        assert_eq!(explained(&err).contains("write access"), hinted);
    }
}
