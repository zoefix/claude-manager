//! Claude Manager's part of the user's OpenSSH client settings, which lets this computer's
//! own `ssh` reach an account's Linux as `ssh claude1`.
//!
//! Two places are written. The user's own `~/.ssh/config` gets one marked block that includes
//! Claude Manager's file, and nothing else in it ever changes. The folder
//! `~/.ssh/claude-manager.d` belongs to Claude Manager alone and is rewritten whole.
//!
//! Only files and text are handled here. Callers generate the keys, decide when to write,
//! check the result with `ssh -G`, and keep two changes from running at once.

mod atomic_file;
mod host_section;
mod include_block;
mod managed_dir;
mod user_file;
mod user_hosts;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use cm_model::{InstanceId, Profile, Provider, Slot};
use thiserror::Error;
use zeroize::Zeroizing;

use self::host_section::Platform;
use self::user_file::UserFile;

const SETTINGS_DIR: &str = ".ssh";
const USER_CONFIG_FILE: &str = "config";

/// One account this computer's `ssh` may reach.
#[derive(Clone)]
pub struct SshHost {
    /// What its files and its host key go by, from [`ssh_alias`].
    pub alias: String,
    /// The names given to `ssh`, from [`ssh_name`]. Each gets a section of its own.
    pub names: Vec<String>,
    /// The Linux user to sign in as.
    pub user: String,
    pub instance: InstanceId,
    /// The absolute path of the `cm` program, which carries the connection.
    pub program: PathBuf,
    /// The OpenSSH private key that signs in.
    pub private_key: Zeroizing<String>,
    /// Its public key line.
    pub public_key: String,
    /// The public key line of the SSH server inside the account's Linux.
    pub host_key: String,
}

impl fmt::Debug for SshHost {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SshHost")
            .field("alias", &self.alias)
            .field("names", &self.names)
            .field("user", &self.user)
            .field("instance", &self.instance)
            .field("program", &self.program)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Error)]
pub enum SshConfigError {
    #[error("{} links to {}, outside the home folder", path.display(), target.display())]
    LinksOutsideHome { path: PathBuf, target: PathBuf },
    #[error("{} is not a regular file", path.display())]
    NotAFile { path: PathBuf },
    #[error("{} is not a folder of its own", path.display())]
    NotAFolder { path: PathBuf },
    #[error("{} belongs to another user", path.display())]
    NotOwned { path: PathBuf },
    #[error("{} is larger than 1 MiB", path.display())]
    TooLarge { path: PathBuf },
    /// Writing a new copy in its place would split it from its other names.
    #[error("{} has other hard links", path.display())]
    HardLinked { path: PathBuf },
    #[error("could not read or write {}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// A field that cannot go into SSH's files; nothing was written.
    #[error("the SSH settings for {alias:?} have an invalid {what}")]
    InvalidHost { alias: String, what: &'static str },
}

impl SshConfigError {
    /// The file or folder that could not be used; `None` for an invalid host.
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::LinksOutsideHome { path, .. }
            | Self::NotAFile { path }
            | Self::NotAFolder { path }
            | Self::NotOwned { path }
            | Self::TooLarge { path }
            | Self::HardLinked { path }
            | Self::Io { path, .. } => Some(path),
            Self::InvalidHost { .. } => None,
        }
    }
}

/// A name `ssh` knows the account in `slot` by: the terminal command's name, and a name of
/// their own for development builds so that both can be installed.
pub fn ssh_name(profile: Profile, slot: Slot, provider: Provider) -> String {
    let command = slot.command(provider);
    match profile {
        Profile::Prod => command,
        Profile::Dev => format!("{command}-dev"),
    }
}

/// What the files and the host key of the account in `slot` go by. It is the same whether the
/// account has Claude, Codex or both, so its key outlives a change.
pub fn ssh_alias(profile: Profile, slot: Slot) -> String {
    ssh_name(profile, slot, Provider::Claude)
}

/// Where the settings of one user and profile live.
#[derive(Debug, Clone)]
pub struct SshConfigFiles {
    home: PathBuf,
    folder: &'static str,
}

impl SshConfigFiles {
    /// `home` is the user's home folder, from [`crate::user_home_dir`].
    pub fn new(home: &Path, profile: Profile) -> Self {
        Self {
            home: home.to_owned(),
            folder: match profile {
                Profile::Prod => "claude-manager.d",
                Profile::Dev => "claude-manager-dev.d",
            },
        }
    }

    /// The user's own settings file, `~/.ssh/config`.
    pub fn user_config(&self) -> PathBuf {
        self.settings_dir().join(USER_CONFIG_FILE)
    }

    /// The folder Claude Manager owns: `~/.ssh/claude-manager.d`, or `claude-manager-dev.d`
    /// for development builds.
    pub fn managed_dir(&self) -> PathBuf {
        self.settings_dir().join(self.folder)
    }

    fn settings_dir(&self) -> PathBuf {
        self.home.join(SETTINGS_DIR)
    }

    fn load_user_config(&self) -> Result<UserFile, SshConfigError> {
        UserFile::load(&self.user_config(), &self.home)
    }

    /// Checks, without changing anything, that the user's settings file could take the block.
    pub fn check_user_config(&self) -> Result<(), SshConfigError> {
        self.load_user_config().map(drop)
    }

    /// Those of `aliases` that the user's own settings file already names in a `Host` line.
    /// Claude Manager's block comes first and would silently win over them.
    pub fn conflicting_aliases(&self, aliases: &[&str]) -> Result<Vec<String>, SshConfigError> {
        let file = self.load_user_config()?;
        Ok(aliases
            .iter()
            .filter(|alias| user_hosts::names_host(file.contents(), alias))
            .map(|alias| (*alias).to_owned())
            .collect())
    }

    /// Whether the user's settings file has the block where `ssh` reads it for every host.
    pub fn is_included(&self) -> Result<bool, SshConfigError> {
        let file = self.load_user_config()?;
        Ok(include_block::leads(
            file.contents(),
            &include_block::block(self.folder),
        ))
    }

    /// Rewrites the managed folder to hold exactly `hosts`: their sections, host keys and key
    /// pairs, readable by the user alone. Keys of other accounts are deleted. Never touches
    /// the user's own settings file.
    pub fn write_hosts(&self, hosts: &[SshHost]) -> Result<(), SshConfigError> {
        let entries = host_section::check(hosts, Platform::HOST)?;
        user_file::check_settings_dir(&self.settings_dir(), &self.home)?;
        managed_dir::write(&self.managed_dir(), self.folder, &entries)
    }

    /// The private key the managed folder holds for `alias`, so that rewriting the folder
    /// keeps it. `None` when nothing there could be a key Claude Manager wrote: no file, a
    /// link, or more than a key's worth of text.
    pub fn stored_private_key(
        &self,
        alias: &str,
    ) -> Result<Option<Zeroizing<String>>, SshConfigError> {
        if !host_section::is_alias(alias) {
            return Err(SshConfigError::InvalidHost {
                alias: alias.to_owned(),
                what: "alias",
            });
        }
        user_file::check_settings_dir(&self.settings_dir(), &self.home)?;
        managed_dir::private_key(&self.managed_dir(), alias)
    }

    /// Puts the block first in the user's settings file, creating the file when missing and
    /// leaving every other byte as it is. Returns whether the file changed.
    pub fn add_include(&self) -> Result<bool, SshConfigError> {
        let file = self.load_user_config()?;
        let Some(updated) =
            include_block::with_block(file.contents(), &include_block::block(self.folder))
        else {
            return Ok(false);
        };
        if file.exists() {
            file.write(&updated)?;
            return Ok(true);
        }
        // Marked first: when the folder cannot be made, no file is left behind either.
        let dir = self.managed_dir();
        managed_dir::mark_config_created(&dir)?;
        if let Err(error) = file.write(&updated) {
            let _ = managed_dir::forget_config_created(&dir);
            return Err(error);
        }
        Ok(true)
    }

    /// Takes the block out of the user's settings file, restoring it byte for byte. A file
    /// Claude Manager created is deleted when nothing else was added to it. Returns whether
    /// the block was there.
    pub fn remove_include(&self) -> Result<bool, SshConfigError> {
        let file = self.load_user_config()?;
        let Some(updated) =
            include_block::without_block(file.contents(), &include_block::block(self.folder))
        else {
            return Ok(false);
        };
        let dir = self.managed_dir();
        if updated.is_empty() && managed_dir::is_config_created(&dir) {
            file.delete()?;
        } else {
            file.write(&updated)?;
        }
        managed_dir::forget_config_created(&dir)?;
        Ok(true)
    }

    /// Removes the block and deletes the managed folder with its keys. The keys go even when
    /// the user's file cannot be changed; the error then says why the block is still there.
    pub fn remove(&self) -> Result<(), SshConfigError> {
        let unblocked = self.remove_include();
        managed_dir::remove(&self.managed_dir())?;
        unblocked.map(drop)
    }
}

#[cfg(test)]
mod fixtures;
#[cfg(test)]
#[cfg(unix)]
mod managed_dir_tests;
#[cfg(test)]
#[cfg(unix)]
mod real_program_tests;
#[cfg(test)]
#[cfg(unix)]
mod test_home;
#[cfg(test)]
#[cfg(unix)]
mod user_config_tests;
