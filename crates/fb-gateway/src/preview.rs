use chrono::{DateTime, Duration, Utc};
use fb_crypto::SecretBox;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Claims {
    s: String,
    u: String,
    x: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum SealError {
    #[error("encode the preview claims: {0}")]
    Claims(#[source] serde_json::Error),
    #[error("seal the preview token: {0}")]
    Seal(#[source] fb_crypto::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum Refusal {
    #[error("the preview token was not sealed by this server: {0}")]
    Sealed(#[source] fb_crypto::Error),
    #[error("the preview token does not hold preview claims")]
    Claims,
    #[error("the preview token is for another session")]
    OtherSession,
    #[error("the preview token has expired")]
    Expired,
}

#[must_use]
pub fn token_ttl() -> Duration {
    Duration::hours(8)
}

#[must_use]
pub fn path(session_id: &str) -> String {
    format!("/api/v1/workbench/sessions/{session_id}/preview")
}

pub fn seal(
    secret: &SecretBox,
    session_id: &str,
    user_id: &str,
    ttl: Duration,
    now: DateTime<Utc>,
) -> Result<String, SealError> {
    let claims = Claims {
        s: session_id.to_owned(),
        u: user_id.to_owned(),
        x: (now + ttl).timestamp(),
    };
    let json = serde_json::to_vec(&claims).map_err(SealError::Claims)?;
    secret.encrypt(&json).map_err(SealError::Seal)
}

pub fn open(
    secret: &SecretBox,
    token: &str,
    session_id: &str,
    now: DateTime<Utc>,
) -> Result<String, Refusal> {
    let plain = secret.decrypt(token).map_err(Refusal::Sealed)?;
    let claims: Claims = serde_json::from_slice(&plain).map_err(|_| Refusal::Claims)?;
    if claims.s != session_id {
        return Err(Refusal::OtherSession);
    }
    if now.timestamp() >= claims.x {
        return Err(Refusal::Expired);
    }
    Ok(claims.u)
}

#[must_use]
pub fn split_token(rest: &str) -> (Option<&str>, &str) {
    let (first, remainder) = rest.split_once('/').unwrap_or((rest, ""));
    match first.strip_prefix('~') {
        Some(token) => (Some(token), remainder),
        None => (None, rest),
    }
}

#[must_use]
pub fn redacted(path: &str) -> String {
    const MARK: &str = "/preview/~";
    let Some(at) = path.find(MARK) else {
        return path.to_owned();
    };
    let start = at + MARK.len();
    let end = path[start..].find('/').map_or(path.len(), |n| start + n);
    format!("{}***{}", &path[..start], &path[end..])
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn secret() -> SecretBox {
        SecretBox::new(&[7u8; 32]).unwrap()
    }

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::<Utc>::from_timestamp(1_700_000_000 + seconds, 0).unwrap()
    }

    #[test]
    fn the_path_is_the_previews_own_prefix() {
        assert_eq!(path("s1"), "/api/v1/workbench/sessions/s1/preview");
    }

    #[test]
    fn a_token_opens_for_its_session_until_it_expires() {
        let token = seal(&secret(), "s1", "ana", Duration::minutes(5), at(0)).unwrap();
        assert_eq!(open(&secret(), &token, "s1", at(0)).unwrap(), "ana");
        assert_eq!(open(&secret(), &token, "s1", at(299)).unwrap(), "ana");
        for later in [300, 9_999] {
            let refused = open(&secret(), &token, "s1", at(later)).unwrap_err();
            assert!(matches!(refused, Refusal::Expired), "{later}: {refused:?}");
            assert_eq!(refused.to_string(), "the preview token has expired");
        }
    }

    #[test]
    fn a_token_is_good_for_one_session_only() {
        let token = seal(&secret(), "s1", "ana", Duration::minutes(5), at(0)).unwrap();
        let refused = open(&secret(), &token, "s2", at(1)).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "the preview token is for another session"
        );
    }

    #[test]
    fn a_token_sealed_with_another_key_is_refused() {
        let token = seal(&secret(), "s1", "ana", Duration::minutes(5), at(0)).unwrap();
        let other = SecretBox::new(&[9u8; 32]).unwrap();
        let refused = open(&other, &token, "s1", at(1)).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "the preview token was not sealed by this server: decrypt: message authentication failed"
        );
    }

    #[test]
    fn a_sealed_text_that_is_not_claims_is_refused() {
        let token = secret().encrypt(b"not claims").unwrap();
        let refused = open(&secret(), &token, "s1", at(1)).unwrap_err();
        assert!(matches!(refused, Refusal::Claims), "{refused:?}");
    }

    #[rstest]
    #[case("")]
    #[case("garbage")]
    #[case("AAAA")]
    fn garbage_is_refused(#[case] token: &str) {
        let refused = open(&secret(), token, "s1", at(1)).unwrap_err();
        assert!(matches!(refused, Refusal::Sealed(_)), "{refused:?}");
    }

    #[test]
    fn a_token_is_safe_in_a_url() {
        let token = seal(&secret(), "s1", "ana", Duration::minutes(5), at(0)).unwrap();
        assert!(
            token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }

    #[rstest]
    #[case("~abc/index.html", Some("abc"), "index.html")]
    #[case("~abc/", Some("abc"), "")]
    #[case("~abc", Some("abc"), "")]
    #[case("~/x", Some(""), "x")]
    #[case("~", Some(""), "")]
    #[case("index.html", None, "index.html")]
    #[case("", None, "")]
    #[case("a/~b/c", None, "a/~b/c")]
    #[case("~abc/~def/x", Some("abc"), "~def/x")]
    fn a_token_is_the_first_segment_when_it_starts_with_a_tilde(
        #[case] rest: &str,
        #[case] token: Option<&str>,
        #[case] remainder: &str,
    ) {
        assert_eq!(split_token(rest), (token, remainder));
    }

    #[rstest]
    #[case(
        "/api/v1/workbench/sessions/s1/preview/~SECRET/index.html",
        "/api/v1/workbench/sessions/s1/preview/~***/index.html"
    )]
    #[case(
        "/api/v1/workbench/sessions/s1/preview/~SECRET/",
        "/api/v1/workbench/sessions/s1/preview/~***/"
    )]
    #[case(
        "/api/v1/workbench/sessions/s1/preview/~SECRET",
        "/api/v1/workbench/sessions/s1/preview/~***"
    )]
    #[case(
        "/api/v1/workbench/sessions/s1/preview/index.html",
        "/api/v1/workbench/sessions/s1/preview/index.html"
    )]
    #[case("/api/v1/units", "/api/v1/units")]
    fn a_token_never_appears_in_a_logged_path(#[case] path: &str, #[case] logged: &str) {
        assert_eq!(redacted(path), logged);
        assert!(!redacted(path).contains("SECRET"));
    }
}
