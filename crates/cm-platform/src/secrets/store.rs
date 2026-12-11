//! What every platform's secret store offers.

use cm_model::{BrowserKeyId, ProxyCredentials, ProxyId, VoicePart};
use zeroize::Zeroizing;

use super::SecretError;
use crate::BrowserEncryptionKey;

/// The item holding the phone remote's pairings.
pub(super) const PAIRINGS_ACCOUNT: &str = "remote:pairings";
/// Five phones take about 2.5 KB. The macOS keychain documents no limit for one item;
/// Windows Credential Manager keeps 2,560 bytes per credential, so there the blob is split
/// into eight pieces at most.
pub const PAIRINGS_LIMIT: usize = 16 * 1024;

/// The longest voice input API key kept; real ones are a few hundred bytes at most.
pub const VOICE_KEY_LIMIT: usize = 4096;

pub(super) fn check_voice_key_size(value: &[u8]) -> Result<(), SecretError> {
    if value.len() > VOICE_KEY_LIMIT {
        return Err(SecretError::TooLarge {
            limit: VOICE_KEY_LIMIT,
        });
    }
    Ok(())
}

pub(super) fn check_pairings_size(value: &[u8]) -> Result<(), SecretError> {
    if value.len() > PAIRINGS_LIMIT {
        return Err(SecretError::TooLarge {
            limit: PAIRINGS_LIMIT,
        });
    }
    Ok(())
}

pub trait SecretStore: Send + Sync {
    fn proxy_credentials(&self, proxy: ProxyId) -> Result<Option<ProxyCredentials>, SecretError>;
    fn set_proxy_credentials(
        &self,
        proxy: ProxyId,
        credentials: &ProxyCredentials,
    ) -> Result<(), SecretError>;
    /// Succeeds when nothing is stored.
    fn delete_proxy_credentials(&self, proxy: ProxyId) -> Result<(), SecretError>;
    /// The address and credentials of a hidden proxy (one that came with an imported account
    /// copy), as the daemon stored them. Stores that keep none (test doubles) fail every call.
    fn hidden_proxy(&self, _proxy: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Err(super::unsupported())
    }
    fn set_hidden_proxy(&self, _proxy: ProxyId, _value: &[u8]) -> Result<(), SecretError> {
        Err(super::unsupported())
    }
    /// Succeeds when nothing is stored.
    fn delete_hidden_proxy(&self, _proxy: ProxyId) -> Result<(), SecretError> {
        Err(super::unsupported())
    }
    /// The Xray node of a proxy that is not SOCKS5 (compact JSON, with its passwords and
    /// keys), as the daemon stored it. Stores that keep none (test doubles) fail every call.
    fn proxy_core(&self, _proxy: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Err(super::unsupported())
    }
    fn set_proxy_core(&self, _proxy: ProxyId, _value: &[u8]) -> Result<(), SecretError> {
        Err(super::unsupported())
    }
    /// Succeeds when nothing is stored.
    fn delete_proxy_core(&self, _proxy: ProxyId) -> Result<(), SecretError> {
        Err(super::unsupported())
    }
    /// Whether the store answers at all. Only looks something up; never creates anything.
    fn check_access(&self) -> Result<(), SecretError>;
    /// The secrets of an MCP server added in Claude Manager, as the daemon stored them.
    fn mcp_secrets(&self, server: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError>;
    fn set_mcp_secrets(&self, server: &str, value: &[u8]) -> Result<(), SecretError>;
    /// Succeeds when nothing is stored.
    fn delete_mcp_secrets(&self, server: &str) -> Result<(), SecretError>;
    /// The password or private key of a registered SSH server, as the daemon stored it.
    /// Stores that keep no SSH secrets (test doubles) fail every call.
    fn ssh_secret(&self, _server: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Err(super::unsupported())
    }
    fn set_ssh_secret(&self, _server: &str, _value: &[u8]) -> Result<(), SecretError> {
        Err(super::unsupported())
    }
    /// Succeeds when nothing is stored.
    fn delete_ssh_secret(&self, _server: &str) -> Result<(), SecretError> {
        Err(super::unsupported())
    }
    /// The password of an account's keyring in Linux, which keeps Claude Desktop's sign-in
    /// there. Stores that keep none (test doubles) fail every call.
    fn desktop_keyring(&self, _instance: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Err(super::unsupported())
    }
    fn set_desktop_keyring(&self, _instance: &str, _value: &[u8]) -> Result<(), SecretError> {
        Err(super::unsupported())
    }
    /// Succeeds when nothing is stored.
    fn delete_desktop_keyring(&self, _instance: &str) -> Result<(), SecretError> {
        Err(super::unsupported())
    }
    /// The Claude Manager sign-in (the session's refresh token and the keys that go with it),
    /// as the daemon stored it.
    fn session_secret(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError>;
    fn set_session_secret(&self, value: &[u8]) -> Result<(), SecretError>;
    /// Succeeds when nothing is stored.
    fn delete_session_secret(&self) -> Result<(), SecretError>;
    /// The phone remote's pairings: the computer's identity key and every paired phone's
    /// keys, as one blob the daemon wrote, at most [`PAIRINGS_LIMIT`] bytes. A replacement
    /// is all or nothing: a write that fails or is cut short leaves the previous blob.
    /// Stores that keep none (test doubles) fail every call.
    fn pairings(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Err(super::unsupported())
    }
    /// Refuses a blob over [`PAIRINGS_LIMIT`] with [`SecretError::TooLarge`] before storing
    /// anything.
    fn set_pairings(&self, _value: &[u8]) -> Result<(), SecretError> {
        Err(super::unsupported())
    }
    /// Succeeds when nothing is stored.
    fn delete_pairings(&self) -> Result<(), SecretError> {
        Err(super::unsupported())
    }
    /// A voice input service's API key (`voice:asr`, `voice:llm`), as the daemon stored it.
    /// Stores that keep none (test doubles) fail every call.
    fn voice_key(&self, _part: VoicePart) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Err(super::unsupported())
    }
    /// Refuses a key over [`VOICE_KEY_LIMIT`] with [`SecretError::TooLarge`] before storing
    /// anything.
    fn set_voice_key(&self, _part: VoicePart, _value: &[u8]) -> Result<(), SecretError> {
        Err(super::unsupported())
    }
    /// Succeeds when nothing is stored.
    fn delete_voice_key(&self, _part: VoicePart) -> Result<(), SecretError> {
        Err(super::unsupported())
    }
    /// Looks up an opaque key reference, independent of the account UUID.
    fn browser_key(&self, _id: BrowserKeyId) -> Result<Option<BrowserEncryptionKey>, SecretError> {
        Err(SecretError::BrowserKeysUnsupported)
    }
    /// Creates a key without replacing a pre-existing item.
    fn insert_browser_key(
        &self,
        _id: BrowserKeyId,
        _key: &BrowserEncryptionKey,
    ) -> Result<(), SecretError> {
        Err(SecretError::BrowserKeysUnsupported)
    }
    fn delete_browser_key(&self, _id: BrowserKeyId) -> Result<(), SecretError> {
        Err(SecretError::BrowserKeysUnsupported)
    }
    /// Deletes a key only while `owned` accepts its value. A missing key counts as deleted;
    /// `false` means a different key is stored and it was kept.
    fn delete_browser_key_if(
        &self,
        id: BrowserKeyId,
        owned: &dyn Fn(&BrowserEncryptionKey) -> bool,
    ) -> Result<bool, SecretError> {
        match self.browser_key(id)? {
            Some(key) if !owned(&key) => Ok(false),
            Some(_) => self.delete_browser_key(id).map(|()| true),
            None => Ok(true),
        }
    }
}
