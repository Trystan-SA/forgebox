use chrono::{DateTime, Duration, Utc};
use fb_crypto::SecretBox;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Claims {
    s: String,
    u: String,
    x: i64,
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
) -> Result<String, fb_crypto::Error> {
    let claims = Claims {
        s: session_id.to_owned(),
        u: user_id.to_owned(),
        x: (now + ttl).timestamp(),
    };
    let json = serde_json::to_vec(&claims).map_err(|_| fb_crypto::Error::Encrypt)?;
    secret.encrypt(&json)
}

#[must_use]
pub fn open(
    secret: &SecretBox,
    token: &str,
    session_id: &str,
    now: DateTime<Utc>,
) -> Option<String> {
    let claims: Claims = serde_json::from_slice(&secret.decrypt(token).ok()?).ok()?;
    (claims.s == session_id && now.timestamp() < claims.x).then_some(claims.u)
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
        assert_eq!(open(&secret(), &token, "s1", at(0)).as_deref(), Some("ana"));
        assert_eq!(
            open(&secret(), &token, "s1", at(299)).as_deref(),
            Some("ana")
        );
        assert_eq!(open(&secret(), &token, "s1", at(300)), None);
        assert_eq!(open(&secret(), &token, "s1", at(9_999)), None);
    }

    #[test]
    fn a_token_is_good_for_one_session_only() {
        let token = seal(&secret(), "s1", "ana", Duration::minutes(5), at(0)).unwrap();
        assert_eq!(open(&secret(), &token, "s2", at(1)), None);
    }

    #[test]
    fn a_token_sealed_with_another_key_is_refused() {
        let token = seal(&secret(), "s1", "ana", Duration::minutes(5), at(0)).unwrap();
        let other = SecretBox::new(&[9u8; 32]).unwrap();
        assert_eq!(open(&other, &token, "s1", at(1)), None);
    }

    #[rstest]
    #[case("")]
    #[case("garbage")]
    #[case("AAAA")]
    fn garbage_is_refused(#[case] token: &str) {
        assert_eq!(open(&secret(), token, "s1", at(1)), None);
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
