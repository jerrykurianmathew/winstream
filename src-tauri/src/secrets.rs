use crate::error::AppError;
use std::path::Path;
#[cfg(any(not(any(windows, target_os = "macos")), test))]
use std::path::PathBuf;
use std::sync::Arc;

#[cfg(any(windows, target_os = "macos"))]
pub const KEYRING_SERVICE: &str = "WinStream";
pub const SIMKL_TOKEN_KEY: &str = "simkl_oauth";
pub const SYNC_TOKEN_KEY: &str = "winstream_sync_token";
pub const MOVIEBOX_SECRET_KEY: &str = "native_moviebox_secret";
pub const TMDB_API_KEY_SECRET: &str = "tmdb_api_key";

pub trait SecretStore: Send + Sync {
    fn get_secret(&self, key: &str) -> Result<Option<String>, AppError>;
    fn set_secret(&self, key: &str, value: &str) -> Result<(), AppError>;
    fn delete_secret(&self, key: &str) -> Result<(), AppError>;
}

pub fn create_secret_store(app_data_dir: &Path) -> Arc<dyn SecretStore> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        let _ = app_data_dir;
        Arc::new(OsKeyringStore)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Arc::new(AppPrivateFileSecretStore::new(app_data_dir))
    }
}

#[cfg(any(windows, target_os = "macos"))]
pub struct OsKeyringStore;

#[cfg(any(windows, target_os = "macos"))]
impl SecretStore for OsKeyringStore {
    fn get_secret(&self, key: &str) -> Result<Option<String>, AppError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, key).map_err(|e| {
            AppError::TrackerAuthFailed {
                provider: "keyring".to_string(),
                message: e.to_string(),
            }
        })?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(AppError::TrackerAuthFailed {
                provider: "keyring".to_string(),
                message: e.to_string(),
            }),
        }
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), AppError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, key).map_err(|e| {
            AppError::TrackerAuthFailed {
                provider: "keyring".to_string(),
                message: e.to_string(),
            }
        })?;
        entry.set_password(value).map_err(|e| AppError::TrackerAuthFailed {
            provider: "keyring".to_string(),
            message: e.to_string(),
        })
    }

    fn delete_secret(&self, key: &str) -> Result<(), AppError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, key).map_err(|e| {
            AppError::TrackerAuthFailed {
                provider: "keyring".to_string(),
                message: e.to_string(),
            }
        })?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(AppError::TrackerAuthFailed {
                provider: "keyring".to_string(),
                message: e.to_string(),
            }),
        }
    }
}

/// Fallback file-backed secret store used on platforms without an OS keyring
/// backend (Android, Linux, iOS).
///
/// Security boundary: `secrets.json` is encrypted with AES-256-CBC + HMAC-SHA256
/// using domain-separated SHA-256 subkeys derived from `.secrets.key` (32 random
/// bytes from two `Uuid::new_v4()` values). Because `.secrets.key` is stored
/// unencrypted alongside `secrets.json` inside `app_data_dir()`, this prevents
/// casual plaintext inspection and detects tampering, **not** compromise by an
/// attacker who can read `app_data_dir()` (e.g. unencrypted backup, malware, or
/// root access). Confidentiality relies on OS app-sandbox / `0o600` permissions.
#[cfg(any(not(any(windows, target_os = "macos")), test))]
pub struct AppPrivateFileSecretStore {
    path: PathBuf,
    key_path: PathBuf,
    lock: std::sync::Mutex<()>,
}

#[cfg(any(not(any(windows, target_os = "macos")), test))]
impl AppPrivateFileSecretStore {
    pub fn new(app_data_dir: &Path) -> Self {
        Self {
            path: app_data_dir.join("secrets.json"),
            key_path: app_data_dir.join(".secrets.key"),
            lock: std::sync::Mutex::new(()),
        }
    }

    fn load_or_create_key(&self) -> Result<[u8; 32], AppError> {
        if self.key_path.exists() {
            let bytes = std::fs::read(&self.key_path).map_err(|e| AppError::TrackerAuthFailed {
                provider: "keystore".to_string(),
                message: format!("Failed to read secret key file: {e}"),
            })?;
            if bytes.len() == 32 {
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes);
                return Ok(key);
            }
        }
        if let Some(parent) = self.key_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut key = [0u8; 32];
        key[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        key[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        std::fs::write(&self.key_path, key).map_err(|e| AppError::TrackerAuthFailed {
            provider: "keystore".to_string(),
            message: format!("Failed to write secret key file: {e}"),
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.key_path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(key)
    }

    fn derive_subkeys(master: &[u8; 32]) -> ([u8; 32], [u8; 32]) {
        use sha2::{Digest, Sha256};
        let mut enc_hasher = Sha256::new();
        enc_hasher.update(b"winstream-secrets-enc-v1:");
        enc_hasher.update(master);
        let enc: [u8; 32] = enc_hasher.finalize().into();

        let mut mac_hasher = Sha256::new();
        mac_hasher.update(b"winstream-secrets-mac-v1:");
        mac_hasher.update(master);
        let mac: [u8; 32] = mac_hasher.finalize().into();
        (enc, mac)
    }

    fn encrypt_payload(&self, plaintext: &[u8]) -> Result<String, AppError> {
        use aes::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        use hmac::{Hmac, Mac};
        use sha2::Sha256;

        let master = self.load_or_create_key()?;
        let (enc_key, mac_key) = Self::derive_subkeys(&master);
        let iv = *uuid::Uuid::new_v4().as_bytes();
        let ct = cbc::Encryptor::<aes::Aes256>::new(&enc_key.into(), &iv.into())
            .encrypt_padded_vec_mut::<Pkcs7>(plaintext);
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&mac_key).map_err(|e| {
            AppError::TrackerAuthFailed {
                provider: "keystore".to_string(),
                message: e.to_string(),
            }
        })?;
        mac.update(&iv);
        mac.update(&ct);
        let tag = mac.finalize().into_bytes();
        let env = serde_json::json!({
            "v": 1,
            "iv": STANDARD.encode(iv),
            "ct": STANDARD.encode(ct),
            "mac": STANDARD.encode(tag),
        });
        Ok(env.to_string())
    }

    fn decrypt_payload(&self, raw: &str) -> Result<Option<Vec<u8>>, AppError> {
        use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        use hmac::{Hmac, Mac};
        use sha2::Sha256;

        let parsed: serde_json::Value =
            serde_json::from_str(raw).map_err(|e| AppError::TrackerAuthFailed {
                provider: "keystore".to_string(),
                message: format!("Failed to parse secrets store: {e}"),
            })?;
        let is_envelope = parsed.get("v").and_then(|v| v.as_u64()) == Some(1)
            && parsed.get("iv").is_some()
            && parsed.get("ct").is_some()
            && parsed.get("mac").is_some();
        if !is_envelope {
            return Ok(None); // Legacy plaintext JSON map — caller will migrate it.
        }
        let iv_b = STANDARD
            .decode(parsed["iv"].as_str().unwrap_or_default())
            .map_err(|e| AppError::TrackerAuthFailed {
                provider: "keystore".to_string(),
                message: format!("Invalid secrets IV: {e}"),
            })?;
        let ct = STANDARD
            .decode(parsed["ct"].as_str().unwrap_or_default())
            .map_err(|e| AppError::TrackerAuthFailed {
                provider: "keystore".to_string(),
                message: format!("Invalid secrets ciphertext: {e}"),
            })?;
        let tag = STANDARD
            .decode(parsed["mac"].as_str().unwrap_or_default())
            .map_err(|e| AppError::TrackerAuthFailed {
                provider: "keystore".to_string(),
                message: format!("Invalid secrets MAC: {e}"),
            })?;
        if iv_b.len() != 16 {
            return Err(AppError::TrackerAuthFailed {
                provider: "keystore".to_string(),
                message: "Invalid secrets IV length".to_string(),
            });
        }
        let master = self.load_or_create_key()?;
        let (enc_key, mac_key) = Self::derive_subkeys(&master);
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&mac_key).map_err(|e| {
            AppError::TrackerAuthFailed {
                provider: "keystore".to_string(),
                message: e.to_string(),
            }
        })?;
        mac.update(&iv_b);
        mac.update(&ct);
        mac.verify_slice(&tag).map_err(|_| AppError::TrackerAuthFailed {
            provider: "keystore".to_string(),
            message: "Secrets store integrity check failed".to_string(),
        })?;
        let mut iv = [0u8; 16];
        iv.copy_from_slice(&iv_b);
        let pt = cbc::Decryptor::<aes::Aes256>::new(&enc_key.into(), &iv.into())
            .decrypt_padded_vec_mut::<Pkcs7>(&ct)
            .map_err(|_| AppError::TrackerAuthFailed {
                provider: "keystore".to_string(),
                message: "Failed to decrypt secrets store".to_string(),
            })?;
        Ok(Some(pt))
    }

    fn load_map(&self) -> Result<std::collections::HashMap<String, String>, AppError> {
        if !self.path.exists() {
            return Ok(std::collections::HashMap::new());
        }
        let raw = std::fs::read_to_string(&self.path).map_err(|e| AppError::TrackerAuthFailed {
            provider: "keystore".to_string(),
            message: format!("Failed to read secrets store: {e}"),
        })?;
        if let Some(pt) = self.decrypt_payload(&raw)? {
            return serde_json::from_slice(&pt).map_err(|e| AppError::TrackerAuthFailed {
                provider: "keystore".to_string(),
                message: format!("Failed to parse decrypted secrets store: {e}"),
            });
        }
        // Seamless one-time migration from legacy plaintext secrets.json
        let map: std::collections::HashMap<String, String> =
            serde_json::from_str(&raw).map_err(|e| AppError::TrackerAuthFailed {
                provider: "keystore".to_string(),
                message: format!("Failed to parse secrets store: {e}"),
            })?;
        let _ = self.save_map(&map);
        Ok(map)
    }

    fn save_map(&self, map: &std::collections::HashMap<String, String>) -> Result<(), AppError> {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let payload = serde_json::to_vec(map).map_err(|e| AppError::TrackerAuthFailed {
            provider: "keystore".to_string(),
            message: format!("Failed to serialize secrets store: {e}"),
        })?;
        let encrypted = self.encrypt_payload(&payload)?;
        let tmp = self.path.with_extension("json.tmp");
        if std::fs::write(&tmp, encrypted.as_bytes()).is_ok()
            && std::fs::rename(&tmp, &self.path).is_ok()
        {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600));
            }
            return Ok(());
        }
        let _ = std::fs::remove_file(&tmp);
        std::fs::write(&self.path, encrypted.as_bytes()).map_err(|e| AppError::TrackerAuthFailed {
            provider: "keystore".to_string(),
            message: format!("Failed to write secrets store: {e}"),
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }
}

#[cfg(any(not(any(windows, target_os = "macos")), test))]
impl SecretStore for AppPrivateFileSecretStore {
    fn get_secret(&self, key: &str) -> Result<Option<String>, AppError> {
        let _guard = self.lock.lock().map_err(|e| AppError::StorageError {
            message: e.to_string(),
        })?;
        Ok(self.load_map()?.get(key).cloned())
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), AppError> {
        let _guard = self.lock.lock().map_err(|e| AppError::StorageError {
            message: e.to_string(),
        })?;
        let mut map = self.load_map()?;
        map.insert(key.to_string(), value.to_string());
        self.save_map(&map)
    }

    fn delete_secret(&self, key: &str) -> Result<(), AppError> {
        let _guard = self.lock.lock().map_err(|e| AppError::StorageError {
            message: e.to_string(),
        })?;
        let mut map = self.load_map()?;
        map.remove(key);
        self.save_map(&map)
    }
}

#[cfg(test)]
pub struct InMemorySecretStore {
    map: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

#[cfg(test)]
impl InMemorySecretStore {
    pub fn new() -> Self {
        Self {
            map: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }
}

#[cfg(test)]
impl SecretStore for InMemorySecretStore {
    fn get_secret(&self, key: &str) -> Result<Option<String>, AppError> {
        let guard = self.map.lock().map_err(|e| AppError::StorageError {
            message: e.to_string(),
        })?;
        Ok(guard.get(key).cloned())
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), AppError> {
        let mut guard = self.map.lock().map_err(|e| AppError::StorageError {
            message: e.to_string(),
        })?;
        guard.insert(key.to_string(), value.to_string());
        Ok(())
    }

    fn delete_secret(&self, key: &str) -> Result<(), AppError> {
        let mut guard = self.map.lock().map_err(|e| AppError::StorageError {
            message: e.to_string(),
        })?;
        guard.remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_store_roundtrip_set_get_delete() {
        let store = InMemorySecretStore::new();
        assert_eq!(store.get_secret(SIMKL_TOKEN_KEY).unwrap(), None);
        store.set_secret(SIMKL_TOKEN_KEY, "tok_123").unwrap();
        assert_eq!(
            store.get_secret(SIMKL_TOKEN_KEY).unwrap(),
            Some("tok_123".to_string())
        );
        store.delete_secret(SIMKL_TOKEN_KEY).unwrap();
        assert_eq!(store.get_secret(SIMKL_TOKEN_KEY).unwrap(), None);
    }

    #[test]
    fn app_private_file_secret_store_roundtrip() {
        let tmp_dir = std::env::temp_dir().join(format!("winstream-secret-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let store = AppPrivateFileSecretStore::new(&tmp_dir);
        assert_eq!(store.get_secret(SIMKL_TOKEN_KEY).unwrap(), None);
        store.set_secret(SIMKL_TOKEN_KEY, "android_tok_456").unwrap();
        let raw = std::fs::read_to_string(tmp_dir.join("secrets.json")).unwrap();
        assert!(!raw.contains("android_tok_456"), "secret must not be stored in plaintext");
        assert_eq!(
            store.get_secret(SIMKL_TOKEN_KEY).unwrap(),
            Some("android_tok_456".to_string())
        );
        // Verify legacy plaintext migration
        std::fs::write(
            tmp_dir.join("secrets.json"),
            r#"{"simkl_oauth":"legacy_tok_789"}"#,
        )
        .unwrap();
        assert_eq!(
            store.get_secret(SIMKL_TOKEN_KEY).unwrap(),
            Some("legacy_tok_789".to_string())
        );
        let migrated = std::fs::read_to_string(tmp_dir.join("secrets.json")).unwrap();
        assert!(!migrated.contains("legacy_tok_789"), "legacy secret must be re-encrypted");
        store.delete_secret(SIMKL_TOKEN_KEY).unwrap();
        assert_eq!(store.get_secret(SIMKL_TOKEN_KEY).unwrap(), None);
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
