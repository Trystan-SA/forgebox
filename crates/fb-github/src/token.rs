use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rustls_pki_types::PrivateKeyDer;
use rustls_pki_types::pem::{self, PemObject};
use serde::Serialize;

use crate::error::Error;
use crate::secret::Secret;

pub(crate) const BACKDATED_SECS: u64 = 60;
pub(crate) const LIFETIME_SECS: u64 = 9 * 60;

const HEADER: &[u8] = br#"{"alg":"RS256","typ":"JWT"}"#;

#[derive(Serialize)]
struct Claims<'a> {
    iat: u64,
    exp: u64,
    iss: &'a str,
}

fn refused_key(reason: impl Into<String>) -> Error {
    Error::Key {
        reason: reason.into(),
    }
}

fn unreadable_pem(err: &pem::Error) -> String {
    match err {
        pem::Error::Base64Decode(_) => "its body is not base64".to_owned(),
        other => other.to_string(),
    }
}

fn key_pair(pem: &Secret) -> Result<RsaKeyPair, Error> {
    let der = PrivateKeyDer::from_pem_slice(pem.expose().as_bytes())
        .map_err(|err| refused_key(unreadable_pem(&err)))?;
    match &der {
        PrivateKeyDer::Pkcs1(key) => RsaKeyPair::from_der(key.secret_pkcs1_der()),
        PrivateKeyDer::Pkcs8(key) => RsaKeyPair::from_pkcs8(key.secret_pkcs8_der()),
        _ => return Err(refused_key("it is not a PKCS#1 or PKCS#8 key")),
    }
    .map_err(|rejected| refused_key(format!("the key was rejected: {rejected}")))
}

pub(crate) fn app_token(client_id: &str, pem: &Secret, now: u64) -> Result<Secret, Error> {
    let key = key_pair(pem)?;
    let claims = serde_json::to_vec(&Claims {
        iat: now.saturating_sub(BACKDATED_SECS),
        exp: now.saturating_add(LIFETIME_SECS),
        iss: client_id,
    })
    .map_err(|err| Error::Sign {
        reason: format!("encode the claims: {err}"),
    })?;
    let message = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(HEADER),
        URL_SAFE_NO_PAD.encode(claims)
    );
    let mut signature = vec![0; key.public_modulus_len()];
    key.sign(
        &RSA_PKCS1_SHA256,
        &SystemRandom::new(),
        message.as_bytes(),
        &mut signature,
    )
    .map_err(|err| Error::Sign {
        reason: format!("the RSA signer refused: {err}"),
    })?;
    Ok(Secret::new(format!(
        "{message}.{}",
        URL_SAFE_NO_PAD.encode(signature)
    )))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::OnceLock;

    use aws_lc_rs::encoding::AsDer;
    use aws_lc_rs::rsa::KeySize;
    use aws_lc_rs::signature::{KeyPair, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
    use base64::engine::general_purpose::STANDARD;
    use rstest::rstest;
    use serde_json::Value;

    use super::*;

    const PKCS8_RSA_2048_PREFIX_LEN: usize = 26;

    pub(crate) struct TestKey {
        pub(crate) pkcs8_pem: Secret,
        pub(crate) pkcs1_pem: Secret,
        public: Vec<u8>,
    }

    fn pem(label: &str, der: &[u8]) -> Secret {
        let body = STANDARD.encode(der);
        let lines: Vec<&str> = body
            .as_bytes()
            .chunks(64)
            .map(|chunk| std::str::from_utf8(chunk).unwrap())
            .collect();
        Secret::new(format!(
            "-----BEGIN {label}-----\n{}\n-----END {label}-----\n",
            lines.join("\n")
        ))
    }

    pub(crate) fn test_key() -> &'static TestKey {
        static KEY: OnceLock<TestKey> = OnceLock::new();
        KEY.get_or_init(|| {
            let pair = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
            let pkcs8 = AsDer::<aws_lc_rs::encoding::Pkcs8V1Der>::as_der(&pair).unwrap();
            let pkcs8 = pkcs8.as_ref();
            assert_eq!(&pkcs8[22..24], &[0x04, 0x82], "PKCS#8 wraps PKCS#1");
            TestKey {
                pkcs8_pem: pem("PRIVATE KEY", pkcs8),
                pkcs1_pem: pem("RSA PRIVATE KEY", &pkcs8[PKCS8_RSA_2048_PREFIX_LEN..]),
                public: pair.public_key().as_ref().to_vec(),
            }
        })
    }

    pub(crate) fn verified_claims(token: &str) -> Value {
        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3, "a JWT has three parts");
        let signature = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
        UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, &test_key().public)
            .verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &signature)
            .expect("signature made by the app's key");
        let header: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0]).unwrap()).unwrap();
        assert_eq!(header["alg"], "RS256");
        assert_eq!(header["typ"], "JWT");
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap()
    }

    #[rstest]
    #[case::pkcs1(&test_key().pkcs1_pem)]
    #[case::pkcs8(&test_key().pkcs8_pem)]
    fn token_is_signed_with_the_key_and_carries_the_claims(#[case] pem: &Secret) {
        let token = app_token("Iv23liClient", pem, 1_800_000_000).unwrap();
        let claims = verified_claims(token.expose());
        assert_eq!(claims["iss"], "Iv23liClient");
        assert_eq!(claims["iat"], 1_800_000_000_u64 - 60);
        assert_eq!(claims["exp"], 1_800_000_000_u64 + 540);
        assert_eq!(claims.as_object().unwrap().len(), 3);
    }

    #[test]
    fn a_token_signed_by_another_key_is_not_verified() {
        let other = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
        let token = app_token("id", &test_key().pkcs8_pem, 1_800_000_000).unwrap();
        let parts: Vec<&str> = token.expose().split('.').collect();
        let signature = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
        let verdict =
            UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, other.public_key().as_ref())
                .verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &signature);
        assert!(verdict.is_err());
    }

    #[rstest]
    #[case::empty("", "no items found")]
    #[case::not_pem("not a key", "no items found")]
    #[case::not_a_key(
        "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n",
        "the key was rejected: "
    )]
    #[case::not_rsa_pkcs1(
        "-----BEGIN RSA PRIVATE KEY-----\nAAAA\n-----END RSA PRIVATE KEY-----\n",
        "the key was rejected: "
    )]
    #[case::certificate(
        "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n",
        "no items found"
    )]
    #[case::body_not_base64(
        "-----BEGIN PRIVATE KEY-----\nsecret-key-material!\n-----END PRIVATE KEY-----\n",
        "its body is not base64"
    )]
    fn anything_but_an_rsa_private_key_is_refused_with_the_reason(
        #[case] pem: &str,
        #[case] reason: &str,
    ) {
        let refused = app_token("id", &Secret::new(pem), 1_800_000_000);
        let Err(Error::Key { reason: got }) = &refused else {
            panic!("{refused:?}");
        };
        assert!(got.starts_with(reason), "{got}");
        let text = refused.unwrap_err().to_string();
        assert!(
            text.starts_with("the app's private key is not an RSA key in PEM: "),
            "{text}"
        );
        assert!(!text.contains("secret-key-material"), "{text}");
    }

    #[test]
    fn a_clock_at_the_epoch_does_not_underflow() {
        let token = app_token("id", &test_key().pkcs8_pem, 10).unwrap();
        assert_eq!(verified_claims(token.expose())["iat"], 0);
    }
}
