use chrono::{DateTime, Duration, Utc};
use fb_crypto::SecretBox;
use serde::{Deserialize, Serialize};

pub const COOKIE: &str = "fb_preview";

#[derive(Serialize, Deserialize)]
struct Claims {
    s: String,
    u: String,
    x: i64,
}

#[must_use]
pub fn access_ttl() -> Duration {
    Duration::minutes(5)
}

#[must_use]
pub fn cookie_ttl() -> Duration {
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
pub fn set_cookie(session_id: &str, token: &str) -> String {
    format!(
        "{COOKIE}={token}; HttpOnly; SameSite=Lax; Path={}; Max-Age={}",
        path(session_id),
        cookie_ttl().num_seconds()
    )
}

#[must_use]
pub fn from_cookie_header(header: &str) -> Option<&str> {
    header
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(name, value)| (name == COOKIE && !value.is_empty()).then_some(value))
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
    fn a_token_is_safe_in_a_url_and_a_cookie() {
        let token = seal(&secret(), "s1", "ana", Duration::minutes(5), at(0)).unwrap();
        assert!(
            token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }

    #[test]
    fn the_cookie_is_http_only_lax_and_scoped_to_the_preview() {
        let header = set_cookie("s1", "tok");
        assert_eq!(
            header,
            "fb_preview=tok; HttpOnly; SameSite=Lax; Path=/api/v1/workbench/sessions/s1/preview; Max-Age=28800"
        );
    }

    #[rstest]
    #[case("fb_preview=abc", Some("abc"))]
    #[case("a=1; fb_preview=abc; b=2", Some("abc"))]
    #[case("a=1;fb_preview=abc", Some("abc"))]
    #[case("a=1; b=2", None)]
    #[case("xfb_preview=abc", None)]
    #[case("fb_preview=", None)]
    #[case("", None)]
    fn the_cookie_is_found_among_others(#[case] header: &str, #[case] expected: Option<&str>) {
        assert_eq!(from_cookie_header(header), expected);
    }
}
