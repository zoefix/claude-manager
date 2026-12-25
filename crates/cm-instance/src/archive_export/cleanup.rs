//! The folder of a private Linux that runs for an export, or for a new account's disk, and is
//! gone after it: `instances/<uuid>/`, beside the accounts' own. A mark in it says so, which no
//! account's folder has. Whoever works in the folder holds the mark until their process ends, and
//! it is the last thing to go: what a daemon left that was killed can be told from an account, and
//! from what another daemon is at work in (`super::leftovers`).

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{InstanceError, Result};
use crate::instance_dir::InstanceDir;

const MARK: &str = ".worker";
const FORMAT: u32 = 1;
/// More than a mark says.
const MARK_LIMIT: u64 = 1024;
/// How long Windows may take to let go of the files of a Linux that has just stopped.
const RELEASE_LIMIT: Duration = Duration::from_secs(10);

/// Goes with everything in its folder when dropped, which blocks.
pub(crate) struct Worker {
    id: Uuid,
    dir: InstanceDir,
    folder: Option<Folder>,
}

impl Worker {
    /// Blocks. A new one in `instances`, with nothing but the mark in its folder.
    pub(crate) fn create(instances: &Path) -> Result<Self> {
        let id = Uuid::new_v4();
        let dir = InstanceDir::new(instances, id);
        let folder = Folder::create(dir.root(), id)
            .map_err(InstanceError::io("creating the folder of a private worker"))?;
        Ok(Self {
            id,
            dir,
            folder: Some(folder),
        })
    }

    pub(crate) fn id(&self) -> Uuid {
        self.id
    }

    pub(crate) fn dir(&self) -> &InstanceDir {
        &self.dir
    }

    /// Once its Linux has stopped. A folder that cannot be removed yet is no reason to give up what
    /// it was for, nor to hide what went wrong with that: it goes the next time, as one of
    /// `super::leftovers`.
    pub(crate) async fn finish(&mut self) {
        if let Err(error) = self.remove().await {
            self.stays(&error);
        }
    }

    pub(crate) async fn remove(&mut self) -> Result<()> {
        let Some(folder) = self.folder.take() else {
            return Ok(());
        };
        tokio::task::spawn_blocking(move || folder.remove(RELEASE_LIMIT))
            .await
            .map_err(InstanceError::join("cleaning up the private worker"))?
            .map_err(InstanceError::io("cleaning up the private worker"))
    }

    fn stays(&self, error: &dyn std::error::Error) {
        let folder = self.dir.root().display();
        tracing::warn!(%folder, %error, "cannot remove the folder of a private worker yet");
    }

    /// Lets go of the folder without removing it, as the end of its process does.
    #[cfg(test)]
    pub(crate) fn cut_short(mut self) -> InstanceDir {
        drop(self.folder.take());
        self.dir.clone()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(folder) = self.folder.take()
            && let Err(error) = folder.remove(Duration::ZERO)
        {
            self.stays(&error);
        }
    }
}

/// A worker's folder, held: by its worker, or by whoever removes what one left.
pub(super) struct Folder {
    path: PathBuf,
    identity: (u64, u64),
    /// Nothing else gets this identity while the folder is open.
    _open: File,
    mark: Mark,
}

impl Folder {
    /// Marked before anything else is in it.
    fn create(path: &Path, worker: Uuid) -> io::Result<Self> {
        cm_platform::create_private_dir_new(path).map_err(|error| match error {
            // As it is, so that a full disk is still told apart.
            cm_platform::PathsError::Create { source, .. } => source,
            other => io::Error::other(other),
        })?;
        let marked = Self::mark(path, worker);
        if marked.is_err() {
            let _ = fs::remove_dir_all(path);
        }
        marked
    }

    fn mark(path: &Path, worker: Uuid) -> io::Result<Self> {
        let open = open_directory(path)?;
        let mark = Mark::write(path, worker)?;
        // Without its name in the folder the mark would not outlast a power cut.
        #[cfg(unix)]
        open.sync_all()?;
        Self::held(path, open, mark)
    }

    fn held(path: &Path, open: File, mark: Mark) -> io::Result<Self> {
        Ok(Self {
            path: path.to_owned(),
            identity: cm_platform::file_identity(&open)?,
            _open: open,
            mark,
        })
    }

    /// The folder of `worker` at `dir`, if one left it there. `None` for an account's, for one
    /// that somebody is at work in, and when the mark leaves any doubt.
    pub(super) fn left_by(worker: Uuid, dir: &InstanceDir) -> io::Result<Option<Self>> {
        for of_an_account in [dir.record(), dir.creating_marker()] {
            match fs::symlink_metadata(of_an_account) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                found => return found.map(|_| None),
            }
        }
        let path = dir.root();
        let open = open_directory(path)?;
        Mark::take(path, worker)?
            .map(|mark| Self::held(path, open, mark))
            .transpose()
    }

    /// Blocks, trying for as long as `patience` while something in it is held.
    pub(super) fn remove(self, patience: Duration) -> io::Result<()> {
        let deadline = Instant::now() + patience;
        let mut mark = Some(self.mark);
        loop {
            match identity(&self.path) {
                Ok(actual) if actual != self.identity => {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "the folder of a private worker was replaced",
                    ));
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(error) => return Err(error),
            }
            match remove_all(&self.path, &mut mark) {
                Err(error) if Instant::now() < deadline && is_held(&error) => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                done => return done,
            }
        }
    }
}

/// The mark goes last: until then, what is cut short here is still known for what it is.
fn remove_all(folder: &Path, mark: &mut Option<Mark>) -> io::Result<()> {
    // All of them first: some file systems skip entries while others are being removed.
    let entries: Vec<_> = fs::read_dir(folder)?.collect::<io::Result<_>>()?;
    for entry in entries {
        if entry.file_name() == MARK {
            continue;
        }
        unless_gone(if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())
        } else {
            fs::remove_file(entry.path())
        })?;
    }
    // Windows keeps a folder with a file in it that is still open.
    drop(mark.take());
    unless_gone(fs::remove_file(folder.join(MARK)))?;
    unless_gone(fs::remove_dir(folder))
}

fn unless_gone(removed: io::Result<()>) -> io::Result<()> {
    match removed {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

fn is_held(error: &io::Error) -> bool {
    #[cfg(windows)]
    if error.raw_os_error() == Some(32) {
        return true;
    }
    matches!(
        error.kind(),
        io::ErrorKind::PermissionDenied
            | io::ErrorKind::WouldBlock
            | io::ErrorKind::DirectoryNotEmpty
    )
}

/// Says that the folder it is in is a worker's. Locked while somebody holds the folder.
struct Mark {
    _locked: File,
}

#[derive(Serialize, Deserialize)]
struct Said {
    format: u32,
    /// The name of the folder.
    worker: Uuid,
}

impl Mark {
    fn write(folder: &Path, worker: Uuid) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(folder.join(MARK))?;
        // Before it says anything. Whoever looks for leftovers may have it for a moment.
        file.lock()?;
        let said = Said {
            format: FORMAT,
            worker,
        };
        file.write_all(&serde_json::to_vec(&said)?)?;
        file.sync_all()?;
        Ok(Self { _locked: file })
    }

    /// The mark in `folder`, unless somebody holds it or it says anything but `worker`.
    fn take(folder: &Path, worker: Uuid) -> io::Result<Option<Self>> {
        let file = match cm_platform::open_without_links(&folder.join(MARK)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            file => file?,
        };
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(error)) => return Err(error),
        }
        let mut said = Vec::new();
        (&file).take(MARK_LIMIT).read_to_end(&mut said)?;
        let is_its = serde_json::from_slice::<Said>(&said)
            .is_ok_and(|said| said.format == FORMAT && said.worker == worker);
        Ok(is_its.then_some(Self { _locked: file }))
    }
}

fn identity(path: &Path) -> io::Result<(u64, u64)> {
    cm_platform::file_identity(&open_directory(path)?)
}

fn open_directory(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000 | 0x02000000);
    }
    let file: File = options.open(path)?;
    let metadata = file.metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
    }
    if !metadata.is_dir() {
        return Err(io::Error::from(io::ErrorKind::NotADirectory));
    }
    Ok(file)
}

#[cfg(test)]
#[path = "cleanup_tests.rs"]
mod tests;
