//! Persistent per-user Windows Credential Manager storage.

use std::io;

use cm_model::{ProxyCredentials, ProxyId, VoicePart};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
use zeroize::{Zeroize, Zeroizing};

#[path = "browser_keys.rs"]
mod browser_keys;
#[path = "credentials.rs"]
mod credentials;
#[path = "../secrets/memory.rs"]
mod memory;
#[path = "secret_pieces.rs"]
mod secret_pieces;
#[path = "../secrets/slots.rs"]
mod slots;
#[path = "../secrets/store.rs"]
mod store;

use credentials::{
    delete_generic_password, get_generic_password, is_not_found, set_generic_password, target,
};
pub use memory::MemoryStore;
use slots::{Credentials, Slots};
use store::{PAIRINGS_ACCOUNT, check_pairings_size, check_voice_key_size};
pub use store::{PAIRINGS_LIMIT, SecretStore, VOICE_KEY_LIMIT};

/// An account name no item is ever stored under, looked up to check that the keychain answers.
const PROBE_ACCOUNT: &str = "doctor:never-stored";
/// `errSecUserCanceled`, `errSecAuthFailed`, `errSecInteractionNotAllowed`
const DENIED: [i32; 1] = [ERROR_ACCESS_DENIED as i32];

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("access to Windows Credential Manager was denied")]
    Denied(#[source] io::Error),
    #[error("Windows Credential Manager could not complete the request")]
    Failed(#[source] io::Error),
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

/// Generic credentials in Windows Credential Manager: service = app identifier,
/// account = `proxy:<uuid>`, value = JSON `{username, password}`; the Xray node of a proxy
/// that is not SOCKS5 under `proxy-core:<uuid>`; hidden proxies' addresses and
/// credentials under `hidden-proxy:<uuid>`; MCP servers' secrets and SSH
/// servers' passwords and private keys in pieces under `mcp:<id>` and `ssh:<id>`; the phone
/// remote's pairings in two alternating sets of pieces under `remote:pairings` (`slots.rs`);
/// voice input's API keys in pieces under `voice:asr` and `voice:llm`.
#[derive(Debug, Clone)]
pub struct KeychainStore {
    service: String,
}

impl KeychainStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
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

/// A hidden proxy's address and credentials, or its node, are small JSON, well inside one
/// credential.
const HIDDEN_PROXY_LIMIT: usize = 2048;
/// A node's compact JSON is at most 1536 bytes (cm-proxy-link), inside one credential.
const PROXY_CORE_LIMIT: usize = 2048;

/// What a store that keeps no such secret answers.
fn unsupported() -> SecretError {
    SecretError::Failed(io::Error::from(io::ErrorKind::Unsupported))
}

/// The sign-in is small JSON, well inside one credential.
const SESSION_ACCOUNT: &str = "auth:session";
const SESSION_LIMIT: usize = 2048;

fn keychain_error(error: io::Error) -> SecretError {
    if DENIED.contains(&error.raw_os_error().unwrap_or_default()) {
        SecretError::Denied(error)
    } else {
        SecretError::Failed(error)
    }
}

const PAIRINGS: Slots<'static> = Slots {
    item: PAIRINGS_ACCOUNT,
    limit: PAIRINGS_LIMIT,
};

/// This store's credentials, by account name.
struct Namespace<'a>(&'a str);

impl Credentials for Namespace<'_> {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        match get_generic_password(self.0, name) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(error) if is_not_found(&error) => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), SecretError> {
        set_generic_password(self.0, name, value).map_err(keychain_error)
    }

    fn delete(&self, name: &str) -> Result<(), SecretError> {
        match delete_generic_password(self.0, name) {
            Ok(()) => Ok(()),
            Err(error) if is_not_found(&error) => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }
}

impl SecretStore for KeychainStore {
    fn browser_key(
        &self,
        id: cm_model::BrowserKeyId,
    ) -> Result<Option<crate::BrowserEncryptionKey>, SecretError> {
        browser_keys::read(&self.service, id)
    }

    fn insert_browser_key(
        &self,
        id: cm_model::BrowserKeyId,
        key: &crate::BrowserEncryptionKey,
    ) -> Result<(), SecretError> {
        browser_keys::insert(&self.service, id, key)
    }

    fn delete_browser_key(&self, id: cm_model::BrowserKeyId) -> Result<(), SecretError> {
        browser_keys::delete(&self.service, id)
    }

    fn delete_browser_key_if(
        &self,
        id: cm_model::BrowserKeyId,
        owned: &dyn Fn(&crate::BrowserEncryptionKey) -> bool,
    ) -> Result<bool, SecretError> {
        browser_keys::delete_if(&self.service, id, owned)
    }

    fn proxy_credentials(&self, proxy: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        let bytes = match get_generic_password(&self.service, &account(proxy)) {
            Ok(bytes) => Zeroizing::new(bytes),
            Err(error) if is_not_found(&error) => return Ok(None),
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
        set_generic_password(&self.service, &account(proxy), &bytes).map_err(keychain_error)
    }

    fn delete_proxy_credentials(&self, proxy: ProxyId) -> Result<(), SecretError> {
        match delete_generic_password(&self.service, &account(proxy)) {
            Ok(()) => Ok(()),
            Err(error) if is_not_found(&error) => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn hidden_proxy(&self, proxy: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        match get_generic_password(&self.service, &hidden_account(proxy)) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(error) if is_not_found(&error) => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn set_hidden_proxy(&self, proxy: ProxyId, value: &[u8]) -> Result<(), SecretError> {
        if value.len() > HIDDEN_PROXY_LIMIT {
            return Err(SecretError::Failed(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the hidden proxy exceeds the stored size limit",
            )));
        }
        set_generic_password(&self.service, &hidden_account(proxy), value).map_err(keychain_error)
    }

    fn delete_hidden_proxy(&self, proxy: ProxyId) -> Result<(), SecretError> {
        match delete_generic_password(&self.service, &hidden_account(proxy)) {
            Ok(()) => Ok(()),
            Err(error) if is_not_found(&error) => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn proxy_core(&self, proxy: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        match get_generic_password(&self.service, &core_account(proxy)) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(error) if is_not_found(&error) => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn set_proxy_core(&self, proxy: ProxyId, value: &[u8]) -> Result<(), SecretError> {
        if value.len() > PROXY_CORE_LIMIT {
            return Err(SecretError::Failed(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the proxy's settings exceed the stored size limit",
            )));
        }
        set_generic_password(&self.service, &core_account(proxy), value).map_err(keychain_error)
    }

    fn delete_proxy_core(&self, proxy: ProxyId) -> Result<(), SecretError> {
        match delete_generic_password(&self.service, &core_account(proxy)) {
            Ok(()) => Ok(()),
            Err(error) if is_not_found(&error) => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn check_access(&self) -> Result<(), SecretError> {
        match get_generic_password(&self.service, PROBE_ACCOUNT) {
            Ok(_) => Ok(()),
            Err(error) if is_not_found(&error) => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn mcp_secrets(&self, server: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        secret_pieces::read(&self.service, "mcp", server)
    }

    fn set_mcp_secrets(&self, server: &str, value: &[u8]) -> Result<(), SecretError> {
        secret_pieces::write(&self.service, "mcp", server, value)
    }

    fn delete_mcp_secrets(&self, server: &str) -> Result<(), SecretError> {
        secret_pieces::delete(&self.service, "mcp", server)
    }

    fn ssh_secret(&self, server: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        secret_pieces::read(&self.service, "ssh", server)
    }

    fn set_ssh_secret(&self, server: &str, value: &[u8]) -> Result<(), SecretError> {
        secret_pieces::write(&self.service, "ssh", server, value)
    }

    fn delete_ssh_secret(&self, server: &str) -> Result<(), SecretError> {
        secret_pieces::delete(&self.service, "ssh", server)
    }

    fn desktop_keyring(&self, instance: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        secret_pieces::read(&self.service, "desktop", instance)
    }

    fn set_desktop_keyring(&self, instance: &str, value: &[u8]) -> Result<(), SecretError> {
        secret_pieces::write(&self.service, "desktop", instance, value)
    }

    fn delete_desktop_keyring(&self, instance: &str) -> Result<(), SecretError> {
        secret_pieces::delete(&self.service, "desktop", instance)
    }

    fn session_secret(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        match get_generic_password(&self.service, SESSION_ACCOUNT) {
            Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
            Err(error) if is_not_found(&error) => Ok(None),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn set_session_secret(&self, value: &[u8]) -> Result<(), SecretError> {
        if value.len() > SESSION_LIMIT {
            return Err(SecretError::Failed(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the sign-in exceeds the stored size limit",
            )));
        }
        set_generic_password(&self.service, SESSION_ACCOUNT, value).map_err(keychain_error)
    }

    fn delete_session_secret(&self) -> Result<(), SecretError> {
        match delete_generic_password(&self.service, SESSION_ACCOUNT) {
            Ok(()) => Ok(()),
            Err(error) if is_not_found(&error) => Ok(()),
            Err(error) => Err(keychain_error(error)),
        }
    }

    fn pairings(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        PAIRINGS.read(&Namespace(&self.service))
    }

    fn set_pairings(&self, value: &[u8]) -> Result<(), SecretError> {
        check_pairings_size(value)?;
        PAIRINGS.write(&Namespace(&self.service), value)
    }

    fn delete_pairings(&self) -> Result<(), SecretError> {
        PAIRINGS.delete(&Namespace(&self.service))
    }

    fn voice_key(&self, part: VoicePart) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        secret_pieces::read(&self.service, "voice", voice_id(part))
    }

    fn set_voice_key(&self, part: VoicePart, value: &[u8]) -> Result<(), SecretError> {
        check_voice_key_size(value)?;
        secret_pieces::write(&self.service, "voice", voice_id(part), value)
    }

    fn delete_voice_key(&self, part: VoicePart) -> Result<(), SecretError> {
        secret_pieces::delete(&self.service, "voice", voice_id(part))
    }
}

/// `voice:asr` holds the count of the pieces `voice:asr:<n>`.
fn voice_id(part: VoicePart) -> &'static str {
    part.as_str()
}

#[cfg(test)]
#[path = "../secrets/tests.rs"]
mod tests;
