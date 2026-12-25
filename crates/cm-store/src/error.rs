use std::path::PathBuf;

use cm_model::Slot;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("database error")]
    Sqlite(#[from] rusqlite::Error),
    #[error("could not upgrade the database")]
    Migration(#[from] rusqlite_migration::Error),
    #[error("could not upgrade the database a test build of {of} left at schema {version}")]
    TestBuild {
        /// What the build was a test of, such as the crew board.
        of: &'static str,
        version: usize,
        #[source]
        source: rusqlite_migration::Error,
    },
    #[error("the database uses schema {found}, newer than the supported {supported}")]
    TooNew { found: usize, supported: usize },
    #[error("could not back up the database to {path}")]
    Backup {
        path: PathBuf,
        #[source]
        source: BackupError,
    },
    #[error("the name {0:?} is already in use")]
    NameTaken(String),
    #[error("{what} {id} was not found")]
    NotFound { what: &'static str, id: String },
    #[error("account {instance} can't see folder {folder}, so it can't change it")]
    NotShared { folder: String, instance: String },
    #[error("the proxy is still used by {} account(s)", users.len())]
    ProxyInUse {
        users: Vec<Slot>,
        /// What each of `users` goes by, such as `claude2`.
        commands: Vec<String>,
    },
    /// Names of the SSH servers that connect through the proxy.
    #[error("the proxy is still used by {} SSH server(s)", servers.len())]
    ProxyInUseBySshServers { servers: Vec<String> },
    /// Names of the proxies that go through the one being deleted.
    #[error("{} proxies still go through this one", proxies.len())]
    ProxyInUseByProxies { proxies: Vec<String> },
    /// Names of the SSH servers that jump through the one being deleted.
    #[error("{} SSH server(s) still connect through this one", servers.len())]
    SshServerInUse { servers: Vec<String> },
    #[error("at most 64 TCP forwarding rules are supported")]
    PortForwardLimit,
    #[error("an account keeps at most 2000 conversation titles and pins")]
    ConversationLabelLimit,
    /// Another disk location has this id or path already.
    #[error("the disk location {0} is already recorded")]
    DiskLocationTaken(String),
    /// The accounts with their Linux disk there, or on its way there or from there; none when it
    /// is only where new accounts go.
    #[error("the disk location is still used by {} account(s)", users.len())]
    DiskLocationInUse { users: Vec<Slot> },
    #[error("the account's Linux disk is already being moved")]
    DiskMoveInProgress,
    #[error("the account's Linux disk is not where this step of its move starts")]
    DiskMoveMismatch,
    #[error("no slot numbers are left")]
    SlotsExhausted,
    #[error("the stored value {0} is invalid")]
    Corrupt(&'static str),
    #[error("could not encode preferences")]
    Encode(#[source] serde_json::Error),
}

#[derive(Debug, Error)]
pub enum BackupError {
    #[error("could not remove an old backup")]
    Remove(#[source] std::io::Error),
    #[error("could not write the backup")]
    Write(#[source] rusqlite::Error),
}
