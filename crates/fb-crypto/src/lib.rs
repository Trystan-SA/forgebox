use aes_gcm::aead::{Aead, AeadCore, KeyInit, OsRng};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use std::env::VarError;
use std::io::Write;
use std::path::{Path, PathBuf};
use thiserror::Error;
use zeroize::Zeroizing;

pub const ENV_KEY: &str = "FORGEBOX_DB_ENCRYPTION_KEY";

const VERSION_1: u8 = 0x01;
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;

const fn engine(alphabet: &alphabet::Alphabet, mode: DecodePaddingMode) -> GeneralPurpose {
    GeneralPurpose::new(
        alphabet,
        GeneralPurposeConfig::new()
            .with_encode_padding(matches!(mode, DecodePaddingMode::RequireCanonical))
            .with_decode_allow_trailing_bits(true)
            .with_decode_padding_mode(mode),
    )
}

const URL_NO_PAD: GeneralPurpose = engine(&alphabet::URL_SAFE, DecodePaddingMode::RequireNone);
const STD_PADDED: GeneralPurpose = engine(&alphabet::STANDARD, DecodePaddingMode::RequireCanonical);
const STD_NO_PAD: GeneralPurpose = engine(&alphabet::STANDARD, DecodePaddingMode::RequireNone);

#[derive(Debug, Error)]
pub enum Error {
    #[error("{ENV_KEY} is not set; provide a 32-byte key as hex or base64")]
    KeyNotSet,
    #[error("{ENV_KEY} is not valid UTF-8; provide a 32-byte key as hex or base64")]
    KeyNotUnicode,
    #[error("decode {ENV_KEY}: key must be 32 bytes encoded as hex or base64")]
    KeyEncoding,
    #[error("key must be 32 bytes, got {len}")]
    KeyLength { len: usize },
    #[error("decode envelope: {0}")]
    EnvelopeEncoding(#[source] base64::DecodeError),
    #[error("envelope too short")]
    EnvelopeTooShort,
    #[error("unsupported envelope version 0x{version:02x}")]
    UnsupportedVersion { version: u8 },
    #[error("decrypt: message authentication failed")]
    Decrypt,
    #[error("encrypt: seal failed")]
    Encrypt,
    #[error("key file {path}: {source}")]
    KeyFile {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("key file {path} has mode {mode:o}; restrict it to 0600")]
    KeyFilePermissions { path: PathBuf, mode: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    Env,
    File,
    Generated,
}

pub struct SecretBox {
    cipher: Aes256Gcm,
}

impl std::fmt::Debug for SecretBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretBox").finish_non_exhaustive()
    }
}

impl SecretBox {
    pub fn from_env() -> Result<Self, Error> {
        let raw = env_key(std::env::var(ENV_KEY))?;
        Self::from_encoded_key(&raw)
    }

    pub fn from_env_or_file(path: &Path) -> Result<(Self, KeySource), Error> {
        Self::from_value_or_file(std::env::var(ENV_KEY), path)
    }

    fn from_value_or_file(
        value: Result<String, VarError>,
        path: &Path,
    ) -> Result<(Self, KeySource), Error> {
        let raw = env_key(value)?;
        if !raw.is_empty() {
            return Ok((Self::from_encoded_key(&raw)?, KeySource::Env));
        }
        match create_key_file(path) {
            Ok(key) => Ok((Self::from_encoded_key(&key)?, KeySource::Generated)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                let key = read_key_file(path)?;
                Ok((Self::from_encoded_key(key.trim())?, KeySource::File))
            }
            Err(source) => Err(Error::KeyFile {
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    pub fn from_encoded_key(raw: &str) -> Result<Self, Error> {
        if raw.is_empty() {
            return Err(Error::KeyNotSet);
        }
        let key = decode_key(raw)?;
        Self::new(&key)
    }

    pub fn new(key: &[u8]) -> Result<Self, Error> {
        if key.len() != KEY_LEN {
            return Err(Error::KeyLength { len: key.len() });
        }
        Ok(Self {
            cipher: Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key)),
        })
    }

    pub fn encrypt(&self, plaintext: &[u8]) -> Result<String, Error> {
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let sealed = self
            .cipher
            .encrypt(&nonce, plaintext)
            .map_err(|_| Error::Encrypt)?;
        let mut out = Vec::with_capacity(1 + NONCE_LEN + sealed.len());
        out.push(VERSION_1);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        Ok(URL_NO_PAD.encode(out))
    }

    pub fn decrypt(&self, sealed: &str) -> Result<Vec<u8>, Error> {
        let raw = URL_NO_PAD
            .decode(strip_newlines(sealed))
            .map_err(Error::EnvelopeEncoding)?;
        if raw.len() < 1 + NONCE_LEN + TAG_LEN {
            return Err(Error::EnvelopeTooShort);
        }
        if raw[0] != VERSION_1 {
            return Err(Error::UnsupportedVersion { version: raw[0] });
        }
        let (nonce, ct) = raw[1..].split_at(NONCE_LEN);
        self.cipher
            .decrypt(Nonce::from_slice(nonce), ct)
            .map_err(|_| Error::Decrypt)
    }
}

fn env_key(value: Result<String, VarError>) -> Result<Zeroizing<String>, Error> {
    match value {
        Ok(raw) => Ok(Zeroizing::new(raw)),
        Err(VarError::NotPresent) => Ok(Zeroizing::new(String::new())),
        Err(VarError::NotUnicode(_)) => Err(Error::KeyNotUnicode),
    }
}

fn key_file_error(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::KeyFile {
        path: path.to_path_buf(),
        source,
    }
}

fn create_key_file(path: &Path) -> std::io::Result<Zeroizing<String>> {
    let key = Zeroizing::new(hex::encode(Aes256Gcm::generate_key(OsRng)));
    let staging = path.with_extension(format!("{}.tmp", std::process::id()));
    let linked = write_private(&staging, &key).and_then(|()| std::fs::hard_link(&staging, path));
    let removed = std::fs::remove_file(&staging);
    linked?;
    removed?;
    Ok(key)
}

fn write_private(path: &Path, key: &str) -> std::io::Result<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut file = opts.open(path)?;
    file.write_all(key.as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_all()
}

fn read_key_file(path: &Path) -> Result<Zeroizing<String>, Error> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path)
            .map_err(key_file_error(path))?
            .permissions()
            .mode()
            & 0o777;
        if mode & 0o077 != 0 {
            return Err(Error::KeyFilePermissions {
                path: path.to_path_buf(),
                mode,
            });
        }
    }
    std::fs::read_to_string(path)
        .map(Zeroizing::new)
        .map_err(key_file_error(path))
}

fn strip_newlines(s: &str) -> String {
    s.chars().filter(|c| *c != '\r' && *c != '\n').collect()
}

fn decode_key(raw: &str) -> Result<Zeroizing<Vec<u8>>, Error> {
    let candidates = [
        hex::decode(raw).ok(),
        STD_PADDED.decode(strip_newlines(raw)).ok(),
        STD_NO_PAD.decode(strip_newlines(raw)).ok(),
    ];
    candidates
        .into_iter()
        .flatten()
        .map(Zeroizing::new)
        .find(|b| b.len() == KEY_LEN)
        .ok_or(Error::KeyEncoding)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const GO_KEY: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    const GO_CT: &str = "AV-TQ7DBgeI2PA9mlo7PFkX6adRBDcTkMeQ144hRr7RBxaM_IApkiMqiMWar-TVPHhk";
    const GO_CT_EMPTY: &str = "ATbXFzxXC8G7v4xjP4Vt1WejmfssybczXT1Nqhw";

    fn sb() -> SecretBox {
        SecretBox::from_encoded_key(TEST_KEY).unwrap()
    }

    #[test]
    fn key_file_is_generated_then_reused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("encryption.key");
        let (first, source) = SecretBox::from_env_or_file(&path).unwrap();
        assert_eq!(source, KeySource::Generated);
        let (second, source) = SecretBox::from_env_or_file(&path).unwrap();
        assert_eq!(source, KeySource::File);
        let sealed = first.encrypt(b"secret").unwrap();
        assert_eq!(second.decrypt(&sealed).unwrap(), b"secret");
    }

    #[test]
    fn key_file_generation_leaves_no_staging_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("encryption.key");
        SecretBox::from_env_or_file(&path).unwrap();
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["encryption.key"]);
    }

    #[test]
    fn key_file_is_never_overwritten_by_a_late_generator() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("encryption.key");
        std::fs::write(&path, "kept").unwrap();
        let err = create_key_file(&path).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "kept");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn key_file_is_created_with_mode_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("encryption.key");
        SecretBox::from_env_or_file(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn key_file_with_loose_permissions_is_rejected() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("encryption.key");
        SecretBox::from_env_or_file(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let err = SecretBox::from_env_or_file(&path).unwrap_err();
        assert!(matches!(err, Error::KeyFilePermissions { mode: 0o644, .. }));
    }

    #[test]
    fn corrupt_key_file_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("encryption.key");
        SecretBox::from_env_or_file(&path).unwrap();
        std::fs::write(&path, "not-a-key").unwrap();
        let err = SecretBox::from_env_or_file(&path).unwrap_err();
        assert!(matches!(err, Error::KeyEncoding));
    }

    #[test]
    fn the_key_variable_is_read_or_refused() {
        let cases: [(Result<String, VarError>, Option<&str>); 4] = [
            (Ok("abc".to_owned()), Some("abc")),
            (Ok(String::new()), Some("")),
            (Err(VarError::NotPresent), Some("")),
            (Err(VarError::NotUnicode("secret-key".into())), None),
        ];
        for (value, want) in cases {
            match (env_key(value), want) {
                (Ok(raw), Some(want)) => assert_eq!(raw.as_str(), want),
                (Err(err @ Error::KeyNotUnicode), None) => {
                    let text = err.to_string();
                    assert!(text.starts_with(ENV_KEY), "{text}");
                    assert!(!text.contains("secret-key"), "{text}");
                }
                (got, want) => panic!("{:?} for {want:?}", got.map(|raw| raw.len())),
            }
        }
    }

    #[test]
    fn a_key_variable_that_is_not_unicode_never_falls_back_to_the_key_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("encryption.key");
        let refused = SecretBox::from_value_or_file(Err(VarError::NotUnicode("k".into())), &path);
        assert!(matches!(refused, Err(Error::KeyNotUnicode)), "{refused:?}");
        assert!(!path.exists());
    }

    #[test]
    fn requires_key() {
        let err = SecretBox::from_encoded_key("").unwrap_err();
        assert!(matches!(err, Error::KeyNotSet));
        assert!(err.to_string().contains(ENV_KEY));
    }

    #[test]
    fn rejects_short_key() {
        assert!(SecretBox::from_encoded_key("deadbeef").is_err());
    }

    #[test]
    fn rejects_wrong_raw_length() {
        assert!(matches!(
            SecretBox::new(&[0u8; 16]),
            Err(Error::KeyLength { len: 16 })
        ));
    }

    #[test]
    fn accepts_hex_and_base64() {
        let raw = [0x42u8; 32];
        let cases = [
            ("hex", TEST_KEY.to_string()),
            (
                "base64",
                base64::engine::general_purpose::STANDARD.encode(raw),
            ),
            (
                "base64 unpadded",
                base64::engine::general_purpose::STANDARD_NO_PAD.encode(raw),
            ),
        ];
        for (name, k) in cases {
            assert!(SecretBox::from_encoded_key(&k).is_ok(), "{name}");
        }
    }

    #[test]
    fn round_trip() {
        let sb = sb();
        let cases = [
            String::new(),
            "hello".to_string(),
            "x".repeat(4096),
            format!("sk-ant-oat01-{}", "y".repeat(80)),
        ];
        for pt in cases {
            let sealed = sb.encrypt(pt.as_bytes()).unwrap();
            if !pt.is_empty() {
                assert!(
                    !sealed.contains(&pt),
                    "ciphertext must not contain plaintext"
                );
            }
            assert_eq!(sb.decrypt(&sealed).unwrap(), pt.as_bytes());
        }
    }

    #[test]
    fn fresh_nonce_each_call() {
        let sb = sb();
        let a = sb.encrypt(b"same").unwrap();
        let b = sb.encrypt(b"same").unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn rejects_tampered_ciphertext() {
        let sb = sb();
        let sealed = sb.encrypt(b"hello").unwrap();
        let mut raw = URL_NO_PAD.decode(sealed).unwrap();
        let mid = raw.len() / 2;
        raw[mid] ^= 0xFF;
        assert!(matches!(
            sb.decrypt(&URL_NO_PAD.encode(raw)),
            Err(Error::Decrypt)
        ));
    }

    #[test]
    fn rejects_unknown_version() {
        let mut bogus = vec![0xFFu8];
        bogus.extend([0u8; 40]);
        let err = sb().decrypt(&URL_NO_PAD.encode(bogus)).unwrap_err();
        assert!(matches!(err, Error::UnsupportedVersion { version: 0xFF }));
        assert!(err.to_string().contains("version"));
    }

    #[test]
    fn rejects_wrong_key() {
        let sealed = sb().encrypt(b"secret").unwrap();
        let other = SecretBox::new(&[7u8; 32]).unwrap();
        assert!(matches!(other.decrypt(&sealed), Err(Error::Decrypt)));
    }

    #[test]
    fn rejects_malformed_input() {
        let sb = sb();
        assert!(matches!(
            sb.decrypt("!!not base64!!"),
            Err(Error::EnvelopeEncoding(_))
        ));
        assert!(matches!(sb.decrypt(""), Err(Error::EnvelopeTooShort)));
        assert!(matches!(
            sb.decrypt(&URL_NO_PAD.encode([1u8; 10])),
            Err(Error::EnvelopeTooShort)
        ));
    }

    #[test]
    fn opens_value_sealed_by_go() {
        let sb = SecretBox::from_encoded_key(GO_KEY).unwrap();
        assert_eq!(sb.decrypt(GO_CT).unwrap(), b"sk-ant-test-plaintext");
        assert_eq!(sb.decrypt(GO_CT_EMPTY).unwrap(), b"");
    }
}
