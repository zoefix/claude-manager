//! There is no keychain Claude Manager uses on Linux: every request is refused, and whatever runs
//! there keeps its secrets in a [`MemoryStore`].

use std::io;

use cm_model::{ProxyCredentials, ProxyId};
use thiserror::Error;
use zeroize::Zeroizing;

#[path = "../secrets/memory.rs"]
mod memory;
#[cfg(test)]
#[path = "../secrets/slots.rs"]
mod slots;
#[path = "../secrets/store.rs"]
mod store;

pub use memory::MemoryStore;
pub use store::{PAIRINGS_LIMIT, SecretStore, VOICE_KEY_LIMIT};

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("access to the keychain was denied")]
    Denied(#[source] io::Error),
    #[error("the keychain could not complete the request")]
    Failed(#[source] io::Error),
    #[error("a stored secret could not be read")]
    Malformed(#[source] serde_json::Error),
    #[error("the secret is larger than the {limit} bytes this item can hold")]
    TooLarge { limit: usize },
    #[error("a stored secret is incomplete or damaged")]
    Damaged,
}

fn unsupported() -> SecretError {
    SecretError::Failed(crate::linux::unsupported("a keychain"))
}

/// Refuses everything.
#[derive(Debug, Clone)]
pub struct KeychainStore;

impl KeychainStore {
    pub fn new(_service: impl Into<String>) -> Self {
        Self
    }
}

/// The trait refuses the rest by itself.
impl SecretStore for KeychainStore {
    fn proxy_credentials(&self, _proxy: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        Err(unsupported())
    }

    fn set_proxy_credentials(
        &self,
        _proxy: ProxyId,
        _credentials: &ProxyCredentials,
    ) -> Result<(), SecretError> {
        Err(unsupported())
    }

    fn delete_proxy_credentials(&self, _proxy: ProxyId) -> Result<(), SecretError> {
        Err(unsupported())
    }

    fn check_access(&self) -> Result<(), SecretError> {
        Err(unsupported())
    }

    fn mcp_secrets(&self, _server: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Err(unsupported())
    }

    fn set_mcp_secrets(&self, _server: &str, _value: &[u8]) -> Result<(), SecretError> {
        Err(unsupported())
    }

    fn delete_mcp_secrets(&self, _server: &str) -> Result<(), SecretError> {
        Err(unsupported())
    }

    fn session_secret(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Err(unsupported())
    }

    fn set_session_secret(&self, _value: &[u8]) -> Result<(), SecretError> {
        Err(unsupported())
    }

    fn delete_session_secret(&self) -> Result<(), SecretError> {
        Err(unsupported())
    }
}

#[cfg(test)]
#[path = "../secrets/tests.rs"]
mod tests;
