//! In-memory secrets for tests and development, the same on every platform.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_model::{BrowserKeyId, ProxyCredentials, ProxyId, VoicePart};
use secrecy::{ExposeSecret, SecretSlice};
use zeroize::Zeroizing;

use super::store::{check_pairings_size, check_voice_key_size};
use super::{SecretError, SecretStore};
use crate::BrowserEncryptionKey;

#[derive(Debug, Default)]
pub struct MemoryStore {
    entries: Mutex<HashMap<ProxyId, ProxyCredentials>>,
    hidden: Mutex<HashMap<String, SecretSlice<u8>>>,
    cores: Mutex<HashMap<String, SecretSlice<u8>>>,
    mcp: Mutex<HashMap<String, SecretSlice<u8>>>,
    ssh: Mutex<HashMap<String, SecretSlice<u8>>>,
    desktop: Mutex<HashMap<String, SecretSlice<u8>>>,
    session: Mutex<Option<SecretSlice<u8>>>,
    pairings: Mutex<Option<SecretSlice<u8>>>,
    voice: Mutex<HashMap<String, SecretSlice<u8>>>,
    browser: Mutex<HashMap<BrowserKeyId, BrowserEncryptionKey>>,
}

/// The maps stay consistent even if a holder panicked; there is nothing to repair.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read(map: &Mutex<HashMap<String, SecretSlice<u8>>>, key: &str) -> Option<Zeroizing<Vec<u8>>> {
    lock(map)
        .get(key)
        .map(|value| Zeroizing::new(value.expose_secret().to_vec()))
}

fn write(map: &Mutex<HashMap<String, SecretSlice<u8>>>, key: &str, value: &[u8]) {
    lock(map).insert(key.to_owned(), SecretSlice::from(value.to_vec()));
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for MemoryStore {
    fn browser_key(&self, id: BrowserKeyId) -> Result<Option<BrowserEncryptionKey>, SecretError> {
        Ok(lock(&self.browser).get(&id).cloned())
    }

    fn insert_browser_key(
        &self,
        id: BrowserKeyId,
        key: &BrowserEncryptionKey,
    ) -> Result<(), SecretError> {
        match lock(&self.browser).entry(id) {
            Entry::Vacant(entry) => {
                entry.insert(key.clone());
                Ok(())
            }
            Entry::Occupied(_) => Err(SecretError::BrowserKeyExists),
        }
    }

    fn delete_browser_key(&self, id: BrowserKeyId) -> Result<(), SecretError> {
        lock(&self.browser).remove(&id);
        Ok(())
    }

    fn delete_browser_key_if(
        &self,
        id: BrowserKeyId,
        owned: &dyn Fn(&BrowserEncryptionKey) -> bool,
    ) -> Result<bool, SecretError> {
        let mut keys = lock(&self.browser);
        if keys.get(&id).is_some_and(|key| !owned(key)) {
            return Ok(false);
        }
        keys.remove(&id);
        Ok(true)
    }

    fn proxy_credentials(&self, proxy: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        Ok(lock(&self.entries).get(&proxy).cloned())
    }

    fn set_proxy_credentials(
        &self,
        proxy: ProxyId,
        credentials: &ProxyCredentials,
    ) -> Result<(), SecretError> {
        lock(&self.entries).insert(proxy, credentials.clone());
        Ok(())
    }

    fn delete_proxy_credentials(&self, proxy: ProxyId) -> Result<(), SecretError> {
        lock(&self.entries).remove(&proxy);
        Ok(())
    }

    fn hidden_proxy(&self, proxy: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Ok(read(&self.hidden, &proxy.to_string()))
    }

    fn set_hidden_proxy(&self, proxy: ProxyId, value: &[u8]) -> Result<(), SecretError> {
        write(&self.hidden, &proxy.to_string(), value);
        Ok(())
    }

    fn delete_hidden_proxy(&self, proxy: ProxyId) -> Result<(), SecretError> {
        lock(&self.hidden).remove(&proxy.to_string());
        Ok(())
    }

    fn proxy_core(&self, proxy: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Ok(read(&self.cores, &proxy.to_string()))
    }

    fn set_proxy_core(&self, proxy: ProxyId, value: &[u8]) -> Result<(), SecretError> {
        write(&self.cores, &proxy.to_string(), value);
        Ok(())
    }

    fn delete_proxy_core(&self, proxy: ProxyId) -> Result<(), SecretError> {
        lock(&self.cores).remove(&proxy.to_string());
        Ok(())
    }

    fn check_access(&self) -> Result<(), SecretError> {
        Ok(())
    }

    fn mcp_secrets(&self, server: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Ok(read(&self.mcp, server))
    }

    fn set_mcp_secrets(&self, server: &str, value: &[u8]) -> Result<(), SecretError> {
        write(&self.mcp, server, value);
        Ok(())
    }

    fn delete_mcp_secrets(&self, server: &str) -> Result<(), SecretError> {
        lock(&self.mcp).remove(server);
        Ok(())
    }

    fn ssh_secret(&self, server: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Ok(read(&self.ssh, server))
    }

    fn set_ssh_secret(&self, server: &str, value: &[u8]) -> Result<(), SecretError> {
        write(&self.ssh, server, value);
        Ok(())
    }

    fn delete_ssh_secret(&self, server: &str) -> Result<(), SecretError> {
        lock(&self.ssh).remove(server);
        Ok(())
    }

    fn desktop_keyring(&self, instance: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Ok(read(&self.desktop, instance))
    }

    fn set_desktop_keyring(&self, instance: &str, value: &[u8]) -> Result<(), SecretError> {
        write(&self.desktop, instance, value);
        Ok(())
    }

    fn delete_desktop_keyring(&self, instance: &str) -> Result<(), SecretError> {
        lock(&self.desktop).remove(instance);
        Ok(())
    }

    fn session_secret(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Ok(lock(&self.session)
            .as_ref()
            .map(|value| Zeroizing::new(value.expose_secret().to_vec())))
    }

    fn set_session_secret(&self, value: &[u8]) -> Result<(), SecretError> {
        *lock(&self.session) = Some(SecretSlice::from(value.to_vec()));
        Ok(())
    }

    fn delete_session_secret(&self) -> Result<(), SecretError> {
        *lock(&self.session) = None;
        Ok(())
    }

    fn pairings(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Ok(lock(&self.pairings)
            .as_ref()
            .map(|value| Zeroizing::new(value.expose_secret().to_vec())))
    }

    fn set_pairings(&self, value: &[u8]) -> Result<(), SecretError> {
        check_pairings_size(value)?;
        *lock(&self.pairings) = Some(SecretSlice::from(value.to_vec()));
        Ok(())
    }

    fn delete_pairings(&self) -> Result<(), SecretError> {
        *lock(&self.pairings) = None;
        Ok(())
    }

    fn voice_key(&self, part: VoicePart) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Ok(read(&self.voice, part.keychain_account()))
    }

    fn set_voice_key(&self, part: VoicePart, value: &[u8]) -> Result<(), SecretError> {
        check_voice_key_size(value)?;
        write(&self.voice, part.keychain_account(), value);
        Ok(())
    }

    fn delete_voice_key(&self, part: VoicePart) -> Result<(), SecretError> {
        lock(&self.voice).remove(part.keychain_account());
        Ok(())
    }
}
