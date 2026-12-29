//! Where the proxy password is kept: the keyring of the system, or a private file when there is none.

use std::path::PathBuf;
use std::sync::Mutex;

pub trait SecretStore: Send + Sync {
    fn get(&self) -> String;
    fn set(&self, value: &str) -> Result<(), String>;
    /// True when the secret is kept in a plain file because the system has no keyring.
    fn uses_file(&self) -> bool {
        false
    }
}

/// The system keyring (Credential Manager, Keychain, Secret Service), cached in memory.
pub struct KeyringSecret {
    service: String,
    account: String,
    fallback: PathBuf,
    cache: Mutex<Option<String>>,
    file_mode: Mutex<bool>,
}

impl KeyringSecret {
    #[must_use]
    pub fn new(service: &str, account: &str, fallback: PathBuf) -> Self {
        Self {
            service: service.to_owned(),
            account: account.to_owned(),
            fallback,
            cache: Mutex::new(None),
            file_mode: Mutex::new(false),
        }
    }

    fn entry(&self) -> Option<keyring::Entry> {
        keyring::Entry::new(&self.service, &self.account).ok()
    }

    fn read_file(&self) -> Option<String> {
        let text = std::fs::read_to_string(&self.fallback).ok()?;
        serde_json::from_str::<serde_json::Value>(&text)
            .ok()?
            .get("ProxyPassword")?
            .as_str()
            .map(str::to_owned)
    }

    fn write_file(&self, value: &str) -> Result<(), String> {
        if value.is_empty() {
            let _ = std::fs::remove_file(&self.fallback);
            return Ok(());
        }
        let json = serde_json::json!({ "ProxyPassword": value }).to_string();
        crate::files::write_atomic(&self.fallback, json.as_bytes()).map_err(|e| e.to_string())?;
        restrict(&self.fallback);
        Ok(())
    }
}

#[cfg(unix)]
fn restrict(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict(_path: &std::path::Path) {}

impl SecretStore for KeyringSecret {
    fn get(&self) -> String {
        if let Some(value) = lock(&self.cache).clone() {
            return value;
        }
        let value = match self.entry().map(|e| e.get_password()) {
            Some(Ok(password)) => password,
            Some(Err(keyring::Error::NoEntry)) => self.read_file().unwrap_or_default(),
            _ => {
                *lock(&self.file_mode) = true;
                self.read_file().unwrap_or_default()
            }
        };
        *lock(&self.cache) = Some(value.clone());
        value
    }

    fn set(&self, value: &str) -> Result<(), String> {
        let stored = match self.entry() {
            Some(entry) if value.is_empty() => match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(error) => Err(error),
            },
            Some(entry) => entry.set_password(value),
            None => Err(keyring::Error::NoStorageAccess(Box::new(std::io::Error::other(
                "no keyring",
            )))),
        };
        match stored {
            Ok(()) => {
                *lock(&self.file_mode) = false;
                let _ = std::fs::remove_file(&self.fallback);
            }
            Err(_) => {
                *lock(&self.file_mode) = true;
                self.write_file(value)?;
            }
        }
        *lock(&self.cache) = Some(value.to_owned());
        Ok(())
    }

    fn uses_file(&self) -> bool {
        *lock(&self.file_mode)
    }
}

/// Keeps the secret in memory only, for tests.
#[derive(Default)]
pub struct MemorySecret(Mutex<String>);

impl SecretStore for MemorySecret {
    fn get(&self) -> String {
        lock(&self.0).clone()
    }

    fn set(&self, value: &str) -> Result<(), String> {
        *lock(&self.0) = value.to_owned();
        Ok(())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
