//! Secret storage (OS keychain) for passwords and key passphrases.
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use super::target::HopSpec;

pub trait SecretStore: Send + Sync {
    fn get(&self, account: &str) -> Option<String>;
    fn set(&self, account: &str, secret: &str) -> Result<(), String>;
    fn delete(&self, account: &str);
}

const SERVICE: &str = "graphit";

/// The platform keychain (macOS Keychain, Secret Service, Windows Credential Manager).
#[derive(Default)]
pub struct KeyringStore;

impl SecretStore for KeyringStore {
    fn get(&self, account: &str) -> Option<String> {
        keyring::Entry::new(SERVICE, account)
            .ok()?
            .get_password()
            .ok()
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        keyring::Entry::new(SERVICE, account)
            .and_then(|e| e.set_password(secret))
            .map_err(|e| e.to_string())
    }

    fn delete(&self, account: &str) {
        if let Ok(e) = keyring::Entry::new(SERVICE, account) {
            let _ = e.delete_credential();
        }
    }
}

/// In-memory store (tests, or when no keychain is available).
#[derive(Default)]
pub struct MemoryStore(Mutex<HashMap<String, String>>);

impl SecretStore for MemoryStore {
    fn get(&self, account: &str) -> Option<String> {
        self.0.lock().ok()?.get(account).cloned()
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), String> {
        self.0
            .lock()
            .map_err(|e| e.to_string())?
            .insert(account.to_owned(), secret.to_owned());
        Ok(())
    }

    fn delete(&self, account: &str) {
        if let Ok(mut m) = self.0.lock() {
            m.remove(account);
        }
    }
}

pub fn password_account(hop: &HopSpec) -> String {
    format!("pw:{}", hop.label)
}

pub fn passphrase_account(key: &Path) -> String {
    let abs = std::path::absolute(key).unwrap_or_else(|_| key.to_path_buf());
    format!("key:{}", abs.display())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh::target::HopSpec;
    use std::path::Path;

    #[test]
    fn memory_store_roundtrip() {
        let m = MemoryStore::default();
        assert_eq!(m.get("a"), None);
        m.set("a", "geheim").unwrap();
        assert_eq!(m.get("a").as_deref(), Some("geheim"));
        m.delete("a");
        assert_eq!(m.get("a"), None);
    }

    #[test]
    fn account_names() {
        let h = HopSpec::new("u".into(), "h".into(), 2200, None);
        assert_eq!(password_account(&h), "pw:u@h:2200");
        // An already absolute path is kept as it is.
        let key = if cfg!(windows) { r"C:\k\id" } else { "/k/id" };
        assert_eq!(passphrase_account(Path::new(key)), format!("key:{key}"));
    }
}
