//! Penyimpanan sesi passtoken yang terenkripsi AES-256-GCM.
//!
//! Format file: `[versi 1 byte][nonce 12 byte][ciphertext + tag]`.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, AeadCore, KeyInit, OsRng};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

const FORMAT_VERSION: u8 = 1;
const NONCE_LEN: usize = 12;

static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Sesi login Xiaomi yang bisa dipakai ulang.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassTokenSession {
    pub user_id: String,
    pub pass_token: String,
    pub device_id: String,
}

impl fmt::Debug for PassTokenSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PassTokenSession")
            .field("user_id", &self.user_id)
            .field("pass_token", &"<redacted>")
            .field("device_id", &self.device_id)
            .finish()
    }
}

/// Cookie service Mi Community dan waktu pengambilannya.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceToken {
    pub cookies: HashMap<String, String>,
    pub obtained_at_ms: i64,
}

impl fmt::Debug for ServiceToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let keys: Vec<&String> = self.cookies.keys().collect();
        f.debug_struct("ServiceToken")
            .field("cookie_keys", &keys)
            .field("obtained_at_ms", &self.obtained_at_ms)
            .finish()
    }
}

/// Payload dari APK: sesi passtoken ditambah service token opsional.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginBundle {
    pub session: PassTokenSession,
    #[serde(default)]
    pub service_cookies: HashMap<String, String>,
    #[serde(default)]
    pub service_obtained_at_ms: i64,
    /// Petunjuk label dari HP: email/nomor HP yang dipakai login Mi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_hint: Option<String>,
}

impl LoginBundle {
    #[must_use]
    pub fn service_token(&self) -> Option<ServiceToken> {
        if self.service_cookies.is_empty() {
            None
        } else {
            Some(ServiceToken {
                cookies: self.service_cookies.clone(),
                obtained_at_ms: self.service_obtained_at_ms,
            })
        }
    }
}

impl fmt::Debug for LoginBundle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let keys: Vec<&String> = self.service_cookies.keys().collect();
        f.debug_struct("LoginBundle")
            .field("session", &self.session)
            .field("service_cookie_keys", &keys)
            .field("service_obtained_at_ms", &self.service_obtained_at_ms)
            .finish()
    }
}

/// Enkripsi/dekripsi payload sesi dengan satu key AES-256-GCM.
pub struct SessionCipher {
    key: [u8; 32],
}

impl fmt::Debug for SessionCipher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionCipher").finish_non_exhaustive()
    }
}

impl SessionCipher {
    #[must_use]
    pub fn new(key: &[u8; 32]) -> Self {
        Self { key: *key }
    }

    fn aes(&self) -> Aes256Gcm {
        Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&self.key))
    }

    /// Hasil: `[versi][nonce][ciphertext + tag]`.
    pub fn encrypt<T: Serialize>(&self, value: &T) -> Result<Vec<u8>> {
        let plaintext = serde_json::to_vec(value)?;
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ciphertext = self
            .aes()
            .encrypt(&nonce, plaintext.as_slice())
            .map_err(|_| Error::Encrypt)?;

        let mut payload = Vec::with_capacity(1 + NONCE_LEN + ciphertext.len());
        payload.push(FORMAT_VERSION);
        payload.extend_from_slice(&nonce);
        payload.extend_from_slice(&ciphertext);
        Ok(payload)
    }

    pub fn decrypt<T: DeserializeOwned>(&self, payload: &[u8]) -> Result<T> {
        if payload.len() <= 1 + NONCE_LEN || payload[0] != FORMAT_VERSION {
            return Err(Error::InvalidSessionFile);
        }
        let nonce = Nonce::from_slice(&payload[1..1 + NONCE_LEN]);
        let plaintext = self
            .aes()
            .decrypt(nonce, &payload[1 + NONCE_LEN..])
            .map_err(|_| Error::Decrypt)?;
        Ok(serde_json::from_slice(&plaintext)?)
    }
}

/// Penyimpanan sesi per akun di direktori lokal.
pub struct SessionStore {
    dir: PathBuf,
    cipher: SessionCipher,
}

impl fmt::Debug for SessionStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionStore")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl SessionStore {
    /// `key` harus 32 byte acak dari environment/secret manager.
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>, key: &[u8; 32]) -> Self {
        Self {
            dir: dir.into(),
            cipher: SessionCipher::new(key),
        }
    }

    pub fn save(&self, account_id: &str, session: &PassTokenSession) -> Result<()> {
        let path = self.path(account_id, "session")?;
        fs::create_dir_all(&self.dir)?;
        set_dir_permissions(&self.dir)?;
        write_private_atomic(&path, &self.cipher.encrypt(session)?)
    }

    pub fn load(&self, account_id: &str) -> Result<Option<PassTokenSession>> {
        self.read(account_id, "session")
    }

    pub fn save_service_token(&self, account_id: &str, token: &ServiceToken) -> Result<()> {
        let path = self.path(account_id, "service")?;
        fs::create_dir_all(&self.dir)?;
        set_dir_permissions(&self.dir)?;
        write_private_atomic(&path, &self.cipher.encrypt(token)?)
    }

    pub fn load_service_token(&self, account_id: &str) -> Result<Option<ServiceToken>> {
        self.read(account_id, "service")
    }

    pub fn remove(&self, account_id: &str) -> Result<()> {
        for extension in ["session", "service"] {
            let path = self.path(account_id, extension)?;
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }

    fn read<T: DeserializeOwned>(&self, account_id: &str, extension: &str) -> Result<Option<T>> {
        let path = self.path(account_id, extension)?;
        let payload = match fs::read(&path) {
            Ok(payload) => payload,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        Ok(Some(self.cipher.decrypt(&payload)?))
    }

    fn path(&self, account_id: &str, extension: &str) -> Result<PathBuf> {
        let valid = !account_id.is_empty()
            && account_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !valid {
            return Err(Error::InvalidAccountId);
        }
        Ok(self.dir.join(format!("{account_id}.{extension}")))
    }
}

fn write_private_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    // Nama temp unik per panggilan (bukan per file tujuan) agar tulis
    // konkuren ke `.session`/`.service` akun yang sama tidak bertabrakan.
    let unique = format!(
        "{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let tmp = path.with_extension(format!("tmp-{unique}"));
    {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(unix)]
fn set_dir_permissions(dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_dir_permissions(_dir: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "miunlock-war-migate-test-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sample() -> PassTokenSession {
        PassTokenSession {
            user_id: "42".to_string(),
            pass_token: "secret-token".to_string(),
            device_id: "device-1".to_string(),
        }
    }

    #[test]
    fn roundtrip_save_load_remove() {
        let dir = TempDir::new();
        let store = SessionStore::new(dir.path(), &[7u8; 32]);
        assert_eq!(store.load("42").unwrap(), None);

        store.save("42", &sample()).unwrap();
        assert_eq!(store.load("42").unwrap(), Some(sample()));

        store.remove("42").unwrap();
        assert_eq!(store.load("42").unwrap(), None);
        store.remove("42").unwrap();
    }

    #[test]
    fn cipher_roundtrip_and_wrong_key() {
        let payload = SessionCipher::new(&[3u8; 32]).encrypt(&sample()).unwrap();
        assert_eq!(
            SessionCipher::new(&[3u8; 32])
                .decrypt::<PassTokenSession>(&payload)
                .unwrap(),
            sample()
        );
        assert!(matches!(
            SessionCipher::new(&[4u8; 32]).decrypt::<PassTokenSession>(&payload),
            Err(Error::Decrypt)
        ));
    }

    #[test]
    fn login_bundle_roundtrip_and_redaction() {
        let bundle = LoginBundle {
            session: sample(),
            service_cookies: std::collections::HashMap::from([(
                "new_bbs_serviceToken".to_string(),
                "svc-secret".to_string(),
            )]),
            service_obtained_at_ms: 123,
            account_hint: Some("user@example.com".to_string()),
        };
        let payload = SessionCipher::new(&[5u8; 32]).encrypt(&bundle).unwrap();
        let decoded: LoginBundle = SessionCipher::new(&[5u8; 32]).decrypt(&payload).unwrap();
        assert_eq!(decoded, bundle);
        assert_eq!(decoded.service_token().unwrap().cookies.len(), 1);

        let debug = format!("{bundle:?}");
        assert!(!debug.contains("svc-secret"));
        assert!(!debug.contains("secret-token"));
        assert!(debug.contains("new_bbs_serviceToken"));
    }

    #[test]
    fn service_token_roundtrip() {
        let dir = TempDir::new();
        let store = SessionStore::new(dir.path(), &[7u8; 32]);
        assert_eq!(store.load_service_token("42").unwrap(), None);

        let token = ServiceToken {
            cookies: std::collections::HashMap::from([(
                "new_bbs_serviceToken".to_string(),
                "svc".to_string(),
            )]),
            obtained_at_ms: 99,
        };
        store.save_service_token("42", &token).unwrap();
        assert_eq!(store.load_service_token("42").unwrap(), Some(token));

        store.remove("42").unwrap();
        assert_eq!(store.load_service_token("42").unwrap(), None);
    }

    #[test]
    fn wrong_key_cannot_decrypt() {
        let dir = TempDir::new();
        SessionStore::new(dir.path(), &[7u8; 32])
            .save("42", &sample())
            .unwrap();
        let other = SessionStore::new(dir.path(), &[8u8; 32]);
        assert!(matches!(other.load("42"), Err(Error::Decrypt)));
    }

    #[test]
    fn tampered_file_is_rejected() {
        let dir = TempDir::new();
        let store = SessionStore::new(dir.path(), &[7u8; 32]);
        store.save("42", &sample()).unwrap();

        let path = dir.path().join("42.session");
        let mut bytes = fs::read(&path).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        fs::write(&path, bytes).unwrap();

        assert!(matches!(store.load("42"), Err(Error::Decrypt)));
    }

    #[test]
    fn rejects_unsafe_account_ids() {
        let dir = TempDir::new();
        let store = SessionStore::new(dir.path(), &[7u8; 32]);
        for id in ["", "../x", "a/b", "a b"] {
            assert!(matches!(
                store.save(id, &sample()),
                Err(Error::InvalidAccountId)
            ));
        }
    }

    #[cfg(unix)]
    #[test]
    fn file_is_private() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TempDir::new();
        let store = SessionStore::new(dir.path(), &[7u8; 32]);
        store.save("42", &sample()).unwrap();

        let file_mode = fs::metadata(dir.path().join("42.session"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        let dir_mode = fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777;
        assert_eq!(file_mode, 0o600);
        assert_eq!(dir_mode, 0o700);
    }

    #[test]
    fn debug_redacts_token() {
        let debug = format!("{:?}", sample());
        assert!(!debug.contains("secret-token"));
        assert!(debug.contains("42"));
        assert!(debug.contains("device-1"));
    }
}
