//! Secrets in the login keychain. Blocking: the Keychain may wait for the user to answer a
//! prompt.

use cm_model::{BrowserKeyId, ProxyCredentials, ProxyId, VoicePart};
use secrecy::{ExposeSecret, SecretString};
use security_framework::passwords;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::{Zeroize, Zeroizing};

use crate::{BrowserEncryptionKey, KeychainWait};

mod memory;
#[cfg(test)]
mod slots;
mod store;

pub use memory::MemoryStore;
use store::{PAIRINGS_ACCOUNT, check_pairings_size, check_voice_key_size};
pub use store::{PAIRINGS_LIMIT, SecretStore, VOICE_KEY_LIMIT};

/// `errSecItemNotFound`
const ITEM_NOT_FOUND: i32 = -25300;
/// An account name no item is ever stored under, looked up to check that the keychain answers.
const PROBE_ACCOUNT: &str = "doctor:never-stored";
/// `errSecUserCanceled`, `errSecAuthFailed`, `errSecInteractionNotAllowed`
const DENIED: [i32; 3] = [-128, -25293, -25308];
/// `errSecUnimplemented`
const UNIMPLEMENTED: i32 = -4;

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("access to the keychain was denied")]
    Denied(#[source] security_framework::base::Error),
    #[error("the keychain could not complete the request")]
    Failed(#[source] security_framework::base::Error),
    #[error("a stored secret could not be read")]
    Malformed(#[source] serde_json::Error),
    #[error("a stored account browser key is invalid")]
    InvalidBrowserKey,
    #[error("an account browser key already exists")]
    BrowserKeyExists,
    #[error("this secret store does not support account browser keys")]
    BrowserKeysUnsupported,
    #[error("the secret is larger than the {limit} bytes this item can hold")]
    TooLarge { limit: usize },
    #[error("a stored secret is incomplete or damaged")]
    Damaged,
}

/// Generic passwords in the login keychain: service = app identifier,
/// account = `proxy:<uuid>`, value = JSON `{username, password}`; the Xray node of a proxy
/// that is not SOCKS5 under `proxy-core:<uuid>`; hidden proxies' addresses and
/// credentials under `hidden-proxy:<uuid>`; MCP servers' secrets under
/// `mcp:<id>`; SSH servers' passwords and private keys under `ssh:<id>`; browser keys under `browser-key:<key-id>`; the Claude Manager sign-in
/// under `auth:session`; the phone remote's pairings under `remote:pairings`; voice input's API
/// keys under `voice:asr` and `voice:llm`.
#[derive(Debug, Clone)]
pub struct KeychainStore {
    service: String,
    wait: Option<KeychainWait>,
}

impl KeychainStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            wait: None,
        }
    }

    /// Notes every keychain call in `wait` while it runs.
    #[must_use]
    pub fn with_wait_note(mut self, wait: KeychainWait) -> Self {
        self.wait = Some(wait);
        self
    }

    fn noted<T>(&self, call: impl FnOnce() -> T) -> T {
        match &self.wait {
            Some(wait) => wait.during(call),
            None => call(),
        }
    }

    fn get(&self, account: &str) -> Result<Vec<u8>, security_framework::base::Error> {
        self.noted(|| passwords::get_generic_password(&self.service, account))
    }

    fn set(&self, account: &str, value: &[u8]) -> Result<(), security_framework::base::Error> {
        self.noted(|| passwords::set_generic_password(&self.service, account, value))
    }

    fn delete(&self, account: &str) -> Result<(), security_framework::base::Error> {
        self.noted(|| passwords::delete_generic_password(&self.service, account))
    }
}

#[derive(Serialize, Deserialize)]
struct StoredCredentials {
    username: String,
    password: String,
}

impl Drop for StoredCredentials {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

fn account(proxy: ProxyId) -> String {
    format!("proxy:{proxy}")
}

fn hidden_account(proxy: ProxyId) -> String {
    format!("hidden-proxy:{proxy}")
}

fn core_account(proxy: ProxyId) -> String {
    format!("proxy-core:{proxy}")
}

fn mcp_account(server: &str) -> String {
    format!("mcp:{server}")
}

fn ssh_account(server: &str) -> String {
    format!("ssh:{server}")
}

fn desktop_account(instance: &str) -> String {
    format!("desktop:{instance}")
}

/// What a store that keeps no such secret answers.
fn unsupported() -> SecretError {
    SecretError::Failed(security_framework::base::Error::from_code(UNIMPLEMENTED))
}

const SESSION_ACCOUNT: &str = "auth:session";

fn keychain_error(error: security_framework::base::Error) -> SecretError {
    if DENIED.contains(&error.code()) {
        SecretError::Denied(error)
    } else {
        SecretError::Failed(error)
    }
}

impl SecretStore for KeychainStore {
    fn browser_key(&self, id: BrowserKeyId) -> Result<Option<BrowserEncryptionKey>, SecretError> {
        let bytes = match self.get(&format!("browser-key:{id}")) {
            Ok(bytes) => Zeroizing::new(bytes),
            Err(error) if error.code() == ITEM_NOT_FOUND => return Ok(None),
            Err(error) => return Err(keychain_error(error)),
        };
        let key = bytes
            .as_slice()
            .try_into()
            .map_err(|_| SecretError::InvalidBrowserKey)?;
        Ok(Some(BrowserEncryptionKey::from_bytes(key)))
    }

    fn insert_browser_key(
        &self,
        id: BrowserKeyId,
        key: &BrowserEncryptionKey,
    ) -> Result<(), SecretError> {
        use security_framework::os::macos::keychain::SecKeychain;
        self.noted(|| {
            SecKeychain::default()?.add_generic_password(
                &self.service,
                &format!("browser-key:{id}"),
                key.as_bytes(),
            )
        })
        .map_err(|error| {
            if error.code() == -25299 {
                SecretError::BrowserKeyExists
            } else {
                keychain_error(error)
            }
        })
    }

    fn delete_browser_key(&self, id: BrowserKeyId) -> Result<(), SecretError> {
        match self.delete(&format!("browser-key:{id}")) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn proxy_credentials(&self, proxy: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        let bytes = match self.get(&account(proxy)) {
            Ok(bytes) => Zeroizing::new(bytes),
            Err(error) if error.code() == ITEM_NOT_FOUND => return Ok(None),
            Err(error) => return Err(keychain_error(error)),
        };
        let stored: StoredCredentials =
            serde_json::from_slice(&bytes).map_err(SecretError::Malformed)?;
        Ok(Some(ProxyCredentials {
            username: stored.username.clone(),
            password: SecretString::from(stored.password.clone()),
        }))
    }

    fn set_proxy_credentials(
        &self,
        proxy: ProxyId,
        credentials: &ProxyCredentials,
    ) -> Result<(), SecretError> {
        let stored = StoredCredentials {
            username: credentials.username.clone(),
            password: credentials.password.expose_secret().to_owned(),
        };
        let bytes = Zeroizing::new(serde_json::to_vec(&stored).map_err(SecretError::Malformed)?);
        self.set(&account(proxy), &bytes).map_err(keychain_error)
    }

    fn delete_proxy_credentials(&self, proxy: ProxyId) -> Result<(), SecretError> {
        match self.delete(&account(proxy)) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn hidden_proxy(&self, proxy: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        match self.get(&hidden_account(proxy)) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn set_hidden_proxy(&self, proxy: ProxyId, value: &[u8]) -> Result<(), SecretError> {
        self.set(&hidden_account(proxy), value)
            .map_err(keychain_error)
    }

    fn delete_hidden_proxy(&self, proxy: ProxyId) -> Result<(), SecretError> {
        match self.delete(&hidden_account(proxy)) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn proxy_core(&self, proxy: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        match self.get(&core_account(proxy)) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn set_proxy_core(&self, proxy: ProxyId, value: &[u8]) -> Result<(), SecretError> {
        self.set(&core_account(proxy), value)
            .map_err(keychain_error)
    }

    fn delete_proxy_core(&self, proxy: ProxyId) -> Result<(), SecretError> {
        match self.delete(&core_account(proxy)) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn check_access(&self) -> Result<(), SecretError> {
        match self.get(PROBE_ACCOUNT) {
            Ok(_) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn mcp_secrets(&self, server: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        match self.get(&mcp_account(server)) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn set_mcp_secrets(&self, server: &str, value: &[u8]) -> Result<(), SecretError> {
        self.set(&mcp_account(server), value)
            .map_err(keychain_error)
    }

    fn delete_mcp_secrets(&self, server: &str) -> Result<(), SecretError> {
        match self.delete(&mcp_account(server)) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn ssh_secret(&self, server: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        match self.get(&ssh_account(server)) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn set_ssh_secret(&self, server: &str, value: &[u8]) -> Result<(), SecretError> {
        self.set(&ssh_account(server), value)
            .map_err(keychain_error)
    }

    fn delete_ssh_secret(&self, server: &str) -> Result<(), SecretError> {
        match self.delete(&ssh_account(server)) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn desktop_keyring(&self, instance: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        match self.get(&desktop_account(instance)) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn set_desktop_keyring(&self, instance: &str, value: &[u8]) -> Result<(), SecretError> {
        self.set(&desktop_account(instance), value)
            .map_err(keychain_error)
    }

    fn delete_desktop_keyring(&self, instance: &str) -> Result<(), SecretError> {
        match self.delete(&desktop_account(instance)) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn session_secret(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        match self.get(SESSION_ACCOUNT) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn set_session_secret(&self, value: &[u8]) -> Result<(), SecretError> {
        self.set(SESSION_ACCOUNT, value).map_err(keychain_error)
    }

    fn delete_session_secret(&self) -> Result<(), SecretError> {
        match self.delete(SESSION_ACCOUNT) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn pairings(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        match passwords::get_generic_password(&self.service, PAIRINGS_ACCOUNT) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    /// One keychain item, updated in place, so a replacement is atomic.
    fn set_pairings(&self, value: &[u8]) -> Result<(), SecretError> {
        check_pairings_size(value)?;
        passwords::set_generic_password(&self.service, PAIRINGS_ACCOUNT, value)
            .map_err(keychain_error)
    }

    fn delete_pairings(&self) -> Result<(), SecretError> {
        match passwords::delete_generic_password(&self.service, PAIRINGS_ACCOUNT) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn voice_key(&self, part: VoicePart) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        match self.get(part.keychain_account()) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn set_voice_key(&self, part: VoicePart, value: &[u8]) -> Result<(), SecretError> {
        check_voice_key_size(value)?;
        self.set(part.keychain_account(), value)
            .map_err(keychain_error)
    }

    fn delete_voice_key(&self, part: VoicePart) -> Result<(), SecretError> {
        match self.delete(part.keychain_account()) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }
}

#[cfg(test)]
mod tests;
