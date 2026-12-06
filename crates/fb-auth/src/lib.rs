use sha2::{Digest, Sha256};
use thiserror::Error;

const DEFAULT_COST: u32 = 10;

#[derive(Debug, Error)]
pub enum Error {
    #[error("hash password: {0}")]
    Hash(#[source] bcrypt::BcryptError),
    #[error("the stored password hash cannot be checked: {0}")]
    Verify(String),
}

pub fn hash_password(password: &str) -> Result<String, Error> {
    bcrypt::hash(password, DEFAULT_COST).map_err(Error::Hash)
}

pub fn check_password(hash: &str, password: &str) -> Result<bool, Error> {
    bcrypt::verify(password, hash).map_err(|err| Error::Verify(unreadable(&err)))
}

fn unreadable(err: &bcrypt::BcryptError) -> String {
    use bcrypt::BcryptError;
    match err {
        BcryptError::InvalidHash(_) => "it is not a bcrypt hash".to_owned(),
        BcryptError::InvalidPrefix(_) => "its prefix is not 2a, 2b, 2x or 2y".to_owned(),
        BcryptError::InvalidCost(_) => "its cost is not a number".to_owned(),
        BcryptError::InvalidBase64(_) => "its salt or digest is not bcrypt base64".to_owned(),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Admin,
    Manager,
    User,
}

impl Role {
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        match raw {
            "admin" => Self::Admin,
            "manager" => Self::Manager,
            _ => Self::User,
        }
    }

    #[must_use]
    pub fn may_manage(self) -> bool {
        matches!(self, Self::Admin | Self::Manager)
    }
}

#[must_use]
pub fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::admin("admin", Role::Admin, true)]
    #[case::manager("manager", Role::Manager, true)]
    #[case::user("user", Role::User, false)]
    #[case::viewer("viewer", Role::User, false)]
    #[case::empty("", Role::User, false)]
    #[case::capitalised("Admin", Role::User, false)]
    #[case::padded(" admin", Role::User, false)]
    #[case::unknown("owner", Role::User, false)]
    fn only_the_names_of_the_spec_may_manage(
        #[case] raw: &str,
        #[case] role: Role,
        #[case] may_manage: bool,
    ) {
        assert_eq!(Role::parse(raw), role);
        assert_eq!(Role::parse(raw).may_manage(), may_manage);
    }

    #[test]
    fn a_token_hash_is_a_stable_sha256_in_hex() {
        assert_eq!(
            token_hash("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_ne!(token_hash("abc"), token_hash("abd"));
    }

    const GO_HASH: &str = "$2a$10$r0oow.lQh4DqbHy0nWpuC.nKTj4KnPlphv.95akKFvVjP49eTo.K.";
    const GO_HASH_UNICODE: &str = "$2a$10$jyA4LfPFcKJKbswE25btze/6/DjufzlsHetgIhrcrSW.WdBa9AmvW";

    #[test]
    fn hash_password_format() {
        let cases = [
            ("normal password", "correct-horse-battery-staple"),
            ("empty password", ""),
            ("special characters", "p@$$w0rd!#%^&*()"),
            ("unicode", "пароль123"),
        ];
        for (name, pw) in cases {
            let hash = hash_password(pw).unwrap();
            assert!(
                hash.starts_with("$2a$") || hash.starts_with("$2b$"),
                "{name}: got {hash}"
            );
            assert_ne!(pw, hash, "{name}");
        }
    }

    #[test]
    fn hash_password_produces_distinct_hashes() {
        assert_ne!(
            hash_password("secret").unwrap(),
            hash_password("secret").unwrap()
        );
    }

    #[test]
    fn check_password_cases() {
        let cases = [
            ("correct password", "secret", "secret", true),
            ("wrong password", "secret", "wrong", false),
            ("empty against empty", "", "", true),
            ("empty against set", "secret", "", false),
            ("case sensitive", "Secret", "secret", false),
        ];
        for (name, pw, check, want) in cases {
            let hash = hash_password(pw).unwrap();
            assert_eq!(check_password(&hash, check).unwrap(), want, "{name}");
        }
    }

    #[rstest]
    #[case::not_bcrypt("not-a-valid-bcrypt-hash", "it is not a bcrypt hash")]
    #[case::empty("", "it is not a bcrypt hash")]
    #[case::truncated("$2a$10$r0oow.lQh4DqbHy0nWpuC", "it is not a bcrypt hash")]
    #[case::unknown_prefix(
        "$9z$10$r0oow.lQh4DqbHy0nWpuC.nKTj4KnPlphv.95akKFvVjP49eTo.K.",
        "its prefix is not 2a, 2b, 2x or 2y"
    )]
    #[case::cost_not_a_number(
        "$2a$xx$r0oow.lQh4DqbHy0nWpuC.nKTj4KnPlphv.95akKFvVjP49eTo.K.",
        "its cost is not a number"
    )]
    fn a_hash_that_cannot_be_read_is_an_error_that_never_shows_the_hash(
        #[case] hash: &str,
        #[case] reason: &str,
    ) {
        let err = check_password(hash, "anything").unwrap_err();
        assert_eq!(
            err.to_string(),
            format!("the stored password hash cannot be checked: {reason}")
        );
        assert!(std::error::Error::source(&err).is_none());
    }

    #[test]
    fn verifies_hashes_produced_by_go() {
        assert!(check_password(GO_HASH, "correct-horse-battery-staple").unwrap());
        assert!(!check_password(GO_HASH, "wrong").unwrap());
        assert!(check_password(GO_HASH_UNICODE, "пароль123").unwrap());
    }
}
