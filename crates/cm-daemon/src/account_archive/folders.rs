//! The folders a copy is made from, and those it must not be saved in.

use std::io;
use std::path::{Path, PathBuf};

use cm_instance::{InstanceDir, InstanceError};
use cm_model::InstanceId;
use cm_platform::FolderRules;
use cm_proto::ApiError;

use super::error::{ArchiveError, Context, Result, Role};
use super::files;
use crate::account_files;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::runtime::real::mapping;

/// An account's folders. If it has a disk, that has to be there, in the data folder or on another
/// disk: a copy made without it would seem whole but have no Linux.
pub(super) struct AccountFolders {
    pub(super) dir: InstanceDir,
    /// What a failure calls the account.
    account: String,
}

impl AccountFolders {
    /// `None` when there is no such account.
    pub(super) async fn find(
        daemon: &Daemon,
        id: InstanceId,
    ) -> std::result::Result<Option<Self>, ApiError> {
        let Some(account) = daemon.store.call(move |store| store.instance(id)).await? else {
            return Ok(None);
        };
        let folders = Self {
            dir: daemon.disk_locations.dir(&account),
            account: account.command(),
        };
        folders.check().await?;
        // The export itself works in the folder the running account knows.
        let running = daemon
            .instances
            .get(id)
            .and_then(|handle| handle.account().cloned());
        if let Some(real) = running.as_ref().and_then(|account| account.real()) {
            real.find_disk().await?;
        }
        Ok(Some(folders))
    }

    /// Fails with what keeps the account from starting when its disk cannot be reached.
    pub(super) async fn check(&self) -> std::result::Result<(), ApiError> {
        account_files::check_account(&self.dir)
            .await
            .map_err(|error| self.told(error))
    }

    /// For when no disk was found. Fails unless the account never started: any other has had
    /// one, which was moved by hand, say, or went away after [`Self::check`].
    pub(super) async fn check_never_started(&self) -> std::result::Result<(), ApiError> {
        self.check().await?;
        let record = self.dir.record();
        let has_started = tokio::task::spawn_blocking(move || record.try_exists())
            .await
            .map_err(api)?
            .role(Role::AccountFiles)?;
        if !has_started {
            return Ok(());
        }
        let place = self.dir.location().map(|place| place.root.clone());
        Err(self.told(InstanceError::DiskLocationMissing {
            root: place.unwrap_or_else(|| self.dir.vm()),
            source: io::ErrorKind::InvalidData.into(),
        }))
    }

    fn told(&self, error: InstanceError) -> ApiError {
        mapping::instance_error(error, &self.account)
    }
}

/// Where accounts' own files are.
#[derive(Debug, Clone)]
pub(super) struct OwnFolders {
    accounts: PathBuf,
    disks: FolderRules,
}

impl OwnFolders {
    pub(super) fn of(daemon: &Daemon) -> Self {
        Self::new(daemon.paths.instances_dir(), daemon.disk_locations.roots())
    }

    fn new(accounts: PathBuf, disks: Vec<PathBuf>) -> Self {
        Self {
            accounts,
            disks: FolderRules::new(PathBuf::new(), disks),
        }
    }

    /// Blocks. Refuses to save a copy at `path`, whose folder is canonical, among accounts' own
    /// files: in the data folder, or in any folder for disks, known here or not.
    pub(super) fn refuse(&self, path: &Path) -> Result<()> {
        files::directory(&self.accounts).role(Role::AccountFiles)?;
        let accounts = std::fs::canonicalize(&self.accounts).role(Role::AccountFiles)?;
        let is_among_disks = path.starts_with(accounts)
            || self.disks.protected_holding(path).is_some()
            || path
                .ancestors()
                .skip(1)
                .any(|folder| cm_platform::read_disk_location(folder).is_ok());
        if is_among_disks {
            return Err(ArchiveError::AmongDisks);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "folders_tests.rs"]
mod tests;
