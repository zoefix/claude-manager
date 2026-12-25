//! What an export says when it can't take the account's proxy along: whether the proxy has to be
//! entered again or the secret store can't be read, and never that a file is damaged.

use cm_model::{InstanceId, ProxyCredentials, ProxyId};
use cm_platform::{MemoryStore, SecretError, SecretStore};
use cm_proto::{ApiError, ErrorCode};
use zeroize::Zeroizing;

use super::super::error::export_failure;
use super::super::format::ArchivedProxy;
use super::super::front_node_tests::{Destination, archived_plain, import};
use super::super::proxy_archive_tests::{archived_node, manifest};
use super::collect;

/// An account that uses `proxy`, which a copy of `schema` brought.
fn account(proxy: ArchivedProxy, schema: u32) -> Destination {
    let (files, mut copy) = manifest(proxy);
    copy.schema = schema;
    import(&files, copy)
}

/// Why the account can't be exported with what `secrets` keeps.
fn refusal(here: &Destination, secrets: &dyn SecretStore) -> ApiError {
    let refused = collect(&here.store, secrets, here.applied.instance.id);
    export_failure(refused.err().unwrap())
}

/// The code, the reason and the proxy it names.
fn said(error: &ApiError) -> (ErrorCode, Option<&str>, Option<&str>) {
    (error.code, error.param("reason"), error.param("proxy"))
}

/// Finds what `0` keeps for a proxy, and can't read any of it: a Keychain that is locked.
struct Locked<'a>(&'a MemoryStore);

impl SecretStore for Locked<'_> {
    fn proxy_credentials(&self, proxy: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        let stored = self.0.proxy_credentials(proxy)?;
        stored.map_or(Ok(None), |_| Err(SecretError::Damaged))
    }
    fn hidden_proxy(&self, proxy: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        let stored = self.0.hidden_proxy(proxy)?;
        stored.map_or(Ok(None), |_| Err(SecretError::Damaged))
    }
    fn proxy_core(&self, proxy: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        let stored = self.0.proxy_core(proxy)?;
        stored.map_or(Ok(None), |_| Err(SecretError::Damaged))
    }
    fn set_proxy_credentials(&self, _: ProxyId, _: &ProxyCredentials) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn delete_proxy_credentials(&self, _: ProxyId) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn check_access(&self) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn mcp_secrets(&self, _: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Err(SecretError::Damaged)
    }
    fn set_mcp_secrets(&self, _: &str, _: &[u8]) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn delete_mcp_secrets(&self, _: &str) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn session_secret(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Err(SecretError::Damaged)
    }
    fn set_session_secret(&self, _: &[u8]) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn delete_session_secret(&self) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
}

#[test]
fn a_password_that_is_not_stored_here_has_to_be_entered_again() {
    let here = account(archived_plain(), 3);
    let proxy = here.row().id;
    here.secrets.delete_proxy_credentials(proxy).unwrap();
    assert_eq!(
        said(&refusal(&here, &here.secrets)),
        (ErrorCode::KeychainFailed, Some("not_stored"), Some("Route"))
    );
}

/// The computer that imports the copy would call it damaged.
#[test]
fn an_empty_password_has_to_be_entered_again_too() {
    let here = account(archived_plain(), 3);
    let empty = ProxyCredentials {
        username: "user".into(),
        password: "".into(),
    };
    let proxy = here.row().id;
    here.secrets.set_proxy_credentials(proxy, &empty).unwrap();
    assert_eq!(
        said(&refusal(&here, &here.secrets)),
        (ErrorCode::KeychainFailed, Some("not_stored"), Some("Route"))
    );
}

#[test]
fn a_password_that_cannot_be_read_is_not_asked_for_again() {
    for (proxy, schema) in [(archived_plain(), 3), (archived_node(), 4)] {
        let here = account(proxy, schema);
        assert_eq!(
            said(&refusal(&here, &Locked(&here.secrets))),
            (ErrorCode::KeychainFailed, None, None)
        );
    }
}

#[test]
fn a_company_proxy_says_the_same_and_no_name() {
    let company = ArchivedProxy {
        hidden: true,
        ..archived_node()
    };
    let here = account(company, 4);
    let proxy = here.applied.instance.proxy_id.unwrap();
    assert_eq!(
        said(&refusal(&here, &Locked(&here.secrets))),
        (ErrorCode::KeychainFailed, None, None)
    );
    here.secrets.delete_hidden_proxy(proxy).unwrap();
    let missing = refusal(&here, &here.secrets);
    assert_eq!(
        said(&missing),
        (ErrorCode::KeychainFailed, Some("not_stored"), None)
    );
    assert!(!format!("{missing:?}").contains("managed-"), "{missing:?}");
}

#[test]
fn an_account_that_went_away_meanwhile_changed() {
    let here = account(archived_plain(), 3);
    let gone = collect(&here.store, &here.secrets, InstanceId::generate());
    assert_eq!(
        export_failure(gone.err().unwrap()).code,
        ErrorCode::AccountArchiveSourceChanged
    );
}
