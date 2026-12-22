use crate::error::AppError;
use std::path::Path;
#[cfg(any(not(windows), test))]
use std::path::PathBuf;
use std::sync::Arc;

#[cfg(windows)]
pub const KEYRING_SERVICE: &str = "WinStream";
pub const SIMKL_TOKEN_KEY: &str = "simkl_oauth";
pub const SYNC_TOKEN_KEY: &str = "winstream_sync_token";

pub trait SecretStore: Send + Sync {
    fn get_secret(&self, key: &str) -> Result<Option<String>, AppError>;
    fn set_secret(&self, key: &str, value: &str) -> Result<(), AppError>;
    fn delete_secret(&self, key: &str) -> Result<(), AppError>;
}

pub fn create_secret_store(app_data_dir: &Path) -> Arc<dyn SecretStore> {
    #[cfg(windows)]
    {
        let _ = app_data_dir;
        Arc::new(WindowsKeyringStore)
    }
    #[cfg(not(windows))]
    {
        Arc::new(AppPrivateFileSecretStore::new(app_data_dir))
    }
}

#[cfg(windows)]
pub struct WindowsKeyringStore;

#[cfg(windows)]
impl SecretStore for WindowsKeyringStore {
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

#[cfg(any(not(windows), test))]
pub struct AppPrivateFileSecretStore {
    path: PathBuf,
    lock: std::sync::Mutex<()>,
}

#[cfg(any(not(windows), test))]
impl AppPrivateFileSecretStore {
    pub fn new(app_data_dir: &Path) -> Self {
        Self {
            path: app_data_dir.join("secrets.json"),
            lock: std::sync::Mutex::new(()),
        }
    }

    fn load_map(&self) -> Result<std::collections::HashMap<String, String>, AppError> {
        if !self.path.exists() {
            return Ok(std::collections::HashMap::new());
        }
        let raw = std::fs::read_to_string(&self.path).map_err(|e| AppError::TrackerAuthFailed {
            provider: "keystore".to_string(),
            message: format!("Failed to read secrets store: {e}"),
        })?;
        serde_json::from_str(&raw).map_err(|e| AppError::TrackerAuthFailed {
            provider: "keystore".to_string(),
            message: format!("Failed to parse secrets store: {e}"),
        })
    }

    fn save_map(&self, map: &std::collections::HashMap<String, String>) -> Result<(), AppError> {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let payload = serde_json::to_string(map).map_err(|e| AppError::TrackerAuthFailed {
            provider: "keystore".to_string(),
            message: format!("Failed to serialize secrets store: {e}"),
        })?;
        std::fs::write(&self.path, payload.as_bytes()).map_err(|e| AppError::TrackerAuthFailed {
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

#[cfg(any(not(windows), test))]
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
        assert_eq!(
            store.get_secret(SIMKL_TOKEN_KEY).unwrap(),
            Some("android_tok_456".to_string())
        );
        store.delete_secret(SIMKL_TOKEN_KEY).unwrap();
        assert_eq!(store.get_secret(SIMKL_TOKEN_KEY).unwrap(), None);
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
