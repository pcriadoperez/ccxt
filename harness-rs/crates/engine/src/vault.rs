//! Keys live in the operating system's own store: Keychain on macOS, Credential Manager on Windows. Elsewhere they stay
//! in memory for this session and the user is told, because a file protected by a fixed password protects nothing.
use crate::types::Secrets;
use std::collections::BTreeMap;
use std::sync::Mutex;

pub struct Vault {
    data: Mutex<Secrets>,
    #[allow(dead_code)]
    service: String,
    persistent: bool,
    pub problem: Option<String>,
}

const NO_KEYRING: &str = "This computer has no system keyring, so keys are kept in memory and you will need to enter them again next time.";

impl Vault {
    /// Nothing is read or written outside memory. For tests, and for computers without a keyring.
    pub fn memory() -> Vault {
        Vault { data: Default::default(), service: String::new(), persistent: false, problem: Some(NO_KEYRING.into()) }
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub fn open(service: &str) -> Vault {
        let v = |data, persistent, problem: Option<String>| Vault { data: Mutex::new(data), service: service.into(), persistent, problem };
        match keyring::Entry::new(service, "keys").and_then(|e| e.get_password()) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(data) => v(data, true, None),
                Err(_) => v(Default::default(), false, Some("Saved keys could not be read, so please enter them again. The old entry was left as it is.".into())),
            },
            Err(keyring::Error::NoEntry) => v(Default::default(), true, None),
            // Not writable from here on, so that a refused prompt can never overwrite what is stored.
            Err(e) => v(Default::default(), false, Some(format!("The system keyring that protects your saved keys could not be opened, so they were not read. They are still stored. ({e})"))),
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    pub fn open(_service: &str) -> Vault {
        Self::memory()
    }

    pub fn get(&self, name: &str) -> BTreeMap<String, String> {
        self.data.lock().unwrap().get(name).cloned().unwrap_or_default()
    }

    /// Every stored value, so that it can be blanked out of messages.
    pub fn values(&self) -> Vec<String> {
        self.data.lock().unwrap().values().flat_map(|m| m.values().cloned()).filter(|v| v.len() > 6).collect()
    }

    pub fn set(&self, name: &str, values: Option<BTreeMap<String, String>>) -> anyhow::Result<()> {
        let mut data = self.data.lock().unwrap();
        match values {
            Some(v) => data.insert(name.into(), v),
            None => data.remove(name),
        };
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if self.persistent {
            keyring::Entry::new(&self.service, "keys")?.set_password(&serde_json::to_string(&*data)?)?;
        }
        let _ = self.persistent;
        Ok(())
    }
}
