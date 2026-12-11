use cm_model::{BrowserKeyId, ProxyCredentials, ProxyId, VoicePart};
use secrecy::ExposeSecret;
use zeroize::Zeroizing;

use super::{
    KeychainStore, MemoryStore, PAIRINGS_LIMIT, SecretError, SecretStore, VOICE_KEY_LIMIT,
};
use crate::BrowserEncryptionKey;

fn credentials() -> ProxyCredentials {
    ProxyCredentials {
        username: "user".into(),
        password: "secret".into(),
    }
}

fn exercise(store: &dyn SecretStore) {
    store.check_access().unwrap();
    let proxy = ProxyId::generate();
    assert!(store.proxy_credentials(proxy).unwrap().is_none());
    store.set_proxy_credentials(proxy, &credentials()).unwrap();
    let loaded = store.proxy_credentials(proxy).unwrap().unwrap();
    assert_eq!(loaded.username, "user");
    assert_eq!(loaded.password.expose_secret(), "secret");
    store.delete_proxy_credentials(proxy).unwrap();
    store.delete_proxy_credentials(proxy).unwrap();
    assert!(store.proxy_credentials(proxy).unwrap().is_none());

    exercise_proxy_core(store, proxy);

    let server = ProxyId::generate().to_string();
    assert!(store.mcp_secrets(&server).unwrap().is_none());
    let value = vec![b'x'; 6000];
    store.set_mcp_secrets(&server, &value).unwrap();
    store.set_mcp_secrets(&server, b"{}").unwrap();
    assert_eq!(
        store.mcp_secrets(&server).unwrap().unwrap().as_slice(),
        b"{}"
    );
    store.set_mcp_secrets(&server, &value).unwrap();
    assert_eq!(*store.mcp_secrets(&server).unwrap().unwrap(), value);
    store.delete_mcp_secrets(&server).unwrap();
    store.delete_mcp_secrets(&server).unwrap();
    assert!(store.mcp_secrets(&server).unwrap().is_none());

    exercise_ssh(store, &server);

    store.delete_session_secret().unwrap();
    assert!(store.session_secret().unwrap().is_none());
    store.set_session_secret(b"{\"a\":1}").unwrap();
    store.set_session_secret(b"{}").unwrap();
    assert_eq!(store.session_secret().unwrap().unwrap().as_slice(), b"{}");
    store.delete_session_secret().unwrap();
    store.delete_session_secret().unwrap();
    assert!(store.session_secret().unwrap().is_none());

    exercise_pairings(store);
    exercise_voice_keys(store);
}

/// Each service's key apart from the other and from every other secret; a refused key keeps
/// the stored one.
fn exercise_voice_keys(store: &dyn SecretStore) {
    for part in VoicePart::ALL.iter().copied() {
        store.delete_voice_key(part).unwrap();
        assert!(store.voice_key(part).unwrap().is_none());
    }
    store.set_voice_key(VoicePart::Asr, b"asr-key").unwrap();
    store
        .set_voice_key(VoicePart::Llm, &vec![b'k'; VOICE_KEY_LIMIT])
        .unwrap();
    store.set_mcp_secrets("voice:asr", b"mcp").unwrap();
    assert_eq!(
        store.voice_key(VoicePart::Asr).unwrap().unwrap().as_slice(),
        b"asr-key"
    );
    assert!(matches!(
        store.set_voice_key(VoicePart::Asr, &vec![b'k'; VOICE_KEY_LIMIT + 1]),
        Err(SecretError::TooLarge {
            limit: VOICE_KEY_LIMIT
        })
    ));
    assert_eq!(
        store.voice_key(VoicePart::Asr).unwrap().unwrap().as_slice(),
        b"asr-key"
    );
    assert_eq!(
        store.voice_key(VoicePart::Llm).unwrap().unwrap().len(),
        VOICE_KEY_LIMIT
    );
    store.delete_mcp_secrets("voice:asr").unwrap();
    for part in VoicePart::ALL.iter().copied() {
        store.delete_voice_key(part).unwrap();
        store.delete_voice_key(part).unwrap();
        assert!(store.voice_key(part).unwrap().is_none());
    }
}

/// The blob sits beside the sign-in without touching it, and a refused write keeps the
/// previous blob.
fn exercise_pairings(store: &dyn SecretStore) {
    store.delete_pairings().unwrap();
    assert!(store.pairings().unwrap().is_none());
    let large = vec![b'p'; PAIRINGS_LIMIT];
    store.set_pairings(&large).unwrap();
    assert_eq!(*store.pairings().unwrap().unwrap(), large);
    store.set_pairings(br#"{"v":1}"#).unwrap();
    assert_eq!(store.pairings().unwrap().unwrap().as_slice(), br#"{"v":1}"#);
    assert!(matches!(
        store.set_pairings(&vec![b'p'; PAIRINGS_LIMIT + 1]),
        Err(SecretError::TooLarge {
            limit: PAIRINGS_LIMIT
        })
    ));
    assert_eq!(store.pairings().unwrap().unwrap().as_slice(), br#"{"v":1}"#);
    store.set_session_secret(b"{}").unwrap();
    store.delete_pairings().unwrap();
    store.delete_pairings().unwrap();
    assert!(store.pairings().unwrap().is_none());
    assert_eq!(store.session_secret().unwrap().unwrap().as_slice(), b"{}");
    store.delete_session_secret().unwrap();
}

#[test]
fn memory_store_keeps_pairings_apart_from_other_secrets() {
    let store = MemoryStore::new();
    store.set_pairings(b"pairings").unwrap();
    store.set_session_secret(b"session").unwrap();
    store.set_mcp_secrets("remote:pairings", b"mcp").unwrap();
    assert_eq!(store.pairings().unwrap().unwrap().as_slice(), b"pairings");
    store.delete_session_secret().unwrap();
    store.delete_mcp_secrets("remote:pairings").unwrap();
    assert_eq!(store.pairings().unwrap().unwrap().as_slice(), b"pairings");
}

#[test]
fn stores_without_pairings_refuse_instead_of_pretending() {
    struct Bare;
    impl SecretStore for Bare {
        fn proxy_credentials(&self, _: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
            Ok(None)
        }
        fn set_proxy_credentials(
            &self,
            _: ProxyId,
            _: &ProxyCredentials,
        ) -> Result<(), SecretError> {
            Ok(())
        }
        fn delete_proxy_credentials(&self, _: ProxyId) -> Result<(), SecretError> {
            Ok(())
        }
        fn check_access(&self) -> Result<(), SecretError> {
            Ok(())
        }
        fn mcp_secrets(&self, _: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
            Ok(None)
        }
        fn set_mcp_secrets(&self, _: &str, _: &[u8]) -> Result<(), SecretError> {
            Ok(())
        }
        fn delete_mcp_secrets(&self, _: &str) -> Result<(), SecretError> {
            Ok(())
        }
        fn session_secret(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
            Ok(None)
        }
        fn set_session_secret(&self, _: &[u8]) -> Result<(), SecretError> {
            Ok(())
        }
        fn delete_session_secret(&self) -> Result<(), SecretError> {
            Ok(())
        }
    }
    assert!(Bare.pairings().is_err());
    assert!(Bare.set_pairings(b"{}").is_err());
    assert!(Bare.delete_pairings().is_err());
}

/// A node sits beside the same proxy's SOCKS5 credentials and hidden blob without touching
/// either.
fn exercise_proxy_core(store: &dyn SecretStore, proxy: ProxyId) {
    assert!(store.proxy_core(proxy).unwrap().is_none());
    let node = format!(
        r#"{{"outbounds":[{{"type":"vless","tag":"proxy","pad":"{}"}}]}}"#,
        "x".repeat(1400)
    );
    store.set_proxy_core(proxy, node.as_bytes()).unwrap();
    store.set_proxy_credentials(proxy, &credentials()).unwrap();
    store.delete_proxy_credentials(proxy).unwrap();
    assert_eq!(
        store.proxy_core(proxy).unwrap().unwrap().as_slice(),
        node.as_bytes()
    );
    store.set_proxy_core(proxy, b"{}").unwrap();
    assert_eq!(store.proxy_core(proxy).unwrap().unwrap().as_slice(), b"{}");
    assert!(store.proxy_credentials(proxy).unwrap().is_none());
    store.delete_proxy_core(proxy).unwrap();
    store.delete_proxy_core(proxy).unwrap();
    assert!(store.proxy_core(proxy).unwrap().is_none());
}

/// `server` names an MCP server too: the two kinds of secrets never meet.
fn exercise_ssh(store: &dyn SecretStore, server: &str) {
    assert!(store.ssh_secret(server).unwrap().is_none());
    // An RSA key of 16384 bits, as JSON, is about 13 KB.
    let key = vec![b'k'; 20_000];
    store.set_ssh_secret(server, &key).unwrap();
    store
        .set_ssh_secret(server, br#"{"password":"p"}"#)
        .unwrap();
    assert_eq!(
        store.ssh_secret(server).unwrap().unwrap().as_slice(),
        br#"{"password":"p"}"#
    );
    store.set_ssh_secret(server, &key).unwrap();
    store.set_mcp_secrets(server, b"{}").unwrap();
    assert_eq!(*store.ssh_secret(server).unwrap().unwrap(), key);
    store.delete_mcp_secrets(server).unwrap();
    assert_eq!(*store.ssh_secret(server).unwrap().unwrap(), key);
    store.delete_ssh_secret(server).unwrap();
    store.delete_ssh_secret(server).unwrap();
    assert!(store.ssh_secret(server).unwrap().is_none());
}

#[test]
fn memory_store_round_trips() {
    exercise(&MemoryStore::new());
}

fn exercise_browser_keys(store: &dyn SecretStore) {
    let first = BrowserKeyId::generate();
    let second = BrowserKeyId::generate();
    struct Cleanup<'a>(&'a dyn SecretStore, [BrowserKeyId; 2]);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            for key in self.1 {
                let _ = self.0.delete_browser_key(key);
            }
        }
    }
    let _cleanup = Cleanup(store, [first, second]);
    let key = BrowserEncryptionKey::from_bytes([81; 32]);
    let another = BrowserEncryptionKey::from_bytes([29; 32]);
    assert!(store.browser_key(first).unwrap().is_none());
    store.insert_browser_key(first, &key).unwrap();
    store.insert_browser_key(second, &another).unwrap();
    assert!(matches!(
        store.insert_browser_key(first, &another),
        Err(SecretError::BrowserKeyExists)
    ));
    assert_eq!(
        store.browser_key(first).unwrap().unwrap().as_bytes(),
        key.as_bytes()
    );
    store.delete_browser_key(first).unwrap();
    store.delete_browser_key(first).unwrap();
    assert!(store.browser_key(first).unwrap().is_none());
    assert_eq!(
        store.browser_key(second).unwrap().unwrap().as_bytes(),
        another.as_bytes()
    );
    store.delete_browser_key(second).unwrap();
    store.insert_browser_key(second, &another).unwrap();
    assert!(
        !store
            .delete_browser_key_if(second, &|stored| stored.as_bytes() == key.as_bytes())
            .unwrap(),
        "a key this caller does not own must survive"
    );
    assert_eq!(
        store.browser_key(second).unwrap().unwrap().as_bytes(),
        another.as_bytes()
    );
    assert!(
        store
            .delete_browser_key_if(second, &|stored| stored.as_bytes() == another.as_bytes())
            .unwrap()
    );
    assert!(store.browser_key(second).unwrap().is_none());
    assert!(
        store.delete_browser_key_if(second, &|_| false).unwrap(),
        "a missing key has nothing to protect"
    );
}

#[test]
fn browser_keys_are_isolated_and_never_overwrite_existing_material() {
    exercise_browser_keys(&MemoryStore::new());
}

/// Run the signed test program with an unlocked test Mac; uses a fresh Keychain namespace.
#[test]
#[ignore = "creates and removes only new synthetic keys in the real login keychain"]
fn isolated_browser_keychain_copy_keys() {
    let namespace = format!(
        "dev.zoe.claude-manager.copy-test.{}",
        BrowserKeyId::generate()
    );
    exercise_browser_keys(&KeychainStore::new(namespace));
}

/// Uses the real login keychain and may show a prompt. Run with
/// `cargo test -p cm-platform -- --ignored keychain` on a Mac with an unlocked keychain.
#[test]
#[ignore = "touches the real login keychain"]
fn keychain_store_round_trips() {
    let store = KeychainStore::new("dev.zoe.claude-manager.test");
    exercise(&store);
    exercise_browser_keys(&store);
}
