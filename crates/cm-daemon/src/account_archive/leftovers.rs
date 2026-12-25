//! What exports that were cut short left behind: copies of accounts' disks that nothing encrypts,
//! and account copies that were never finished, beside the file the person asked for.
//! In the data folder all of it is this computer's. On another disk the folder of another
//! computer that uses the same place, or of another user of this one, looks the same and may be
//! in use. So an export that works there first notes in the data folder which one is its own, and
//! nothing without such a note ever goes. The folder of the Linux that ran for one is among the
//! accounts' own, and `cm_instance` knows it by the mark in it.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};

use cm_instance::DiskLocation;
use cm_store::{DiskLocationRecord, Store};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use uuid::Uuid;

use super::error::{ArchiveError, Result};
use super::files;
use crate::errors::Chain;

const FORMAT: u32 = 1;
/// Begins the name of the folder an export makes for itself; the rest is random.
const FOLDER: &str = ".cm-export-";
/// The same in the data folder of a Mac, up to 0.1.70.
const OLD_FOLDER: &str = "export-";
/// Ends the name an account copy has until it is finished, which begins like a folder's.
const UNFINISHED: &str = ".part";

/// Where exports work whose account has its disk in the data folder, and where the others keep
/// their notes.
pub(super) fn staging(data: &Path) -> PathBuf {
    data.join("account-archive-export")
}

pub(super) fn folder_name(export: Uuid) -> String {
    format!("{FOLDER}{export}")
}

fn file_name(export: Uuid) -> String {
    format!("{FOLDER}{export}{UNFINISHED}")
}

/// Says in the data folder where an export works on another disk, or beside the file the person
/// asked for: from before anything is made there until that is gone.
pub(super) struct Note {
    path: PathBuf,
    noted: Noted,
}

#[derive(Debug, Serialize, Deserialize)]
struct Noted {
    format: u32,
    export: Uuid,
    /// The folder the export made its own in, or its file.
    parent: PathBuf,
    /// The id of `parent` when that is a place for accounts' disks. It is found again by this
    /// when its disk has another path.
    place: Option<Uuid>,
    /// Whether it made a file there, the account copy until that is finished, and no folder.
    #[serde(default)]
    is_file: bool,
    /// Where the disk with that file was mounted: `parent` may stay when its disk goes away.
    mount: Option<PathBuf>,
}

impl Note {
    pub(super) fn write(
        staging: &Path,
        export: Uuid,
        parent: &Path,
        place: Option<Uuid>,
    ) -> Result<Self> {
        let noted = Noted {
            format: FORMAT,
            export,
            parent: parent.to_owned(),
            place,
            is_file: false,
            mount: None,
        };
        Self::save(staging, noted)
    }

    /// For the file of an account copy in `parent`, until that is finished.
    pub(super) fn of_file(staging: &Path, parent: &Path) -> Result<Self> {
        files::make_directory(staging)?;
        let volume = cm_platform::volume_info(parent).ok();
        let noted = Noted {
            format: FORMAT,
            export: Uuid::new_v4(),
            parent: parent.to_owned(),
            place: None,
            is_file: true,
            mount: volume.map(|volume| volume.mount_point),
        };
        Self::save(staging, noted)
    }

    /// Makes the file this is about. It has to be gone, or have its own name, before the note goes.
    pub(super) fn create_file(&self) -> io::Result<NamedTempFile> {
        tempfile::Builder::new()
            .prefix(&file_name(self.noted.export))
            .rand_bytes(0)
            .tempfile_in(&self.noted.parent)
    }

    fn save(staging: &Path, noted: Noted) -> Result<Self> {
        let note = Self {
            path: staging.join(format!("{}.json", noted.export)),
            noted,
        };
        let mut file = files::fresh(&note.path, false)?;
        file.write_all(&serde_json::to_vec(&note.noted)?)?;
        file.sync_all()?;
        files::sync_directory(staging)?;
        Ok(note)
    }
}

impl Drop for Note {
    fn drop(&mut self) {
        self.noted.settle(&self.noted.parent, &self.path);
    }
}

impl Noted {
    /// What the export made in `parent`.
    fn made_in(&self, parent: &Path) -> PathBuf {
        parent.join(if self.is_file {
            file_name(self.export)
        } else {
            folder_name(self.export)
        })
    }

    /// Whether `parent` is there and still the folder the export worked in.
    fn is_at(&self, parent: &Path) -> bool {
        match self.place {
            Some(id) => cm_platform::read_disk_location(parent).is_ok_and(|found| found.id == id),
            None => parent.is_dir() && self.is_mounted(parent),
        }
    }

    fn is_mounted(&self, parent: &Path) -> bool {
        self.mount.as_ref().is_none_or(|mount| {
            cm_platform::volume_info(parent).is_ok_and(|volume| volume.mount_point == *mount)
        })
    }

    /// The folder the export worked in, where it is now; `None` while its disk is away.
    fn parent_now(&self, known: &[DiskLocationRecord]) -> Option<PathBuf> {
        let known = known
            .iter()
            .find(|location| Some(location.id.as_uuid()) == self.place)
            .map(|location| PathBuf::from(&location.path));
        known
            .into_iter()
            .chain([self.parent.clone()])
            .find(|parent| self.is_at(parent))
    }

    /// Removes the note at `path` once what the export made is gone from `parent`. Nothing is
    /// found on a disk that is away, whatever the system says about it.
    fn settle(&self, parent: &Path, path: &Path) {
        if self.is_at(parent) && is_gone(&self.made_in(parent)) && self.is_at(parent) {
            remove_note(path);
        }
    }
}

/// Something an export left behind.
#[derive(Debug)]
enum Leftover {
    /// Its folder in the data folder.
    Here(PathBuf),
    /// The note about one that is elsewhere, and what it says.
    Elsewhere(PathBuf, Noted),
}

impl Leftover {
    /// Blocks. What cannot be reached or removed stays for the next time.
    fn clear(&self, known: &[DiskLocationRecord]) {
        match self {
            Self::Here(folder) => remove(folder),
            Self::Elsewhere(note, noted) => {
                if let Some(parent) = noted.parent_now(known) {
                    let made = noted.made_in(&parent);
                    if !noted.is_file {
                        remove(&made);
                    } else if !remove_unfinished(&made) {
                        remove_note(note);
                    }
                    noted.settle(&parent, note);
                }
            }
        }
    }

    /// Whether it takes room from an export of an account that has its disk in `place`, or in the
    /// data folder without one. Every export needs some of that folder's disk.
    fn is_in_the_way(&self, place: Option<Uuid>) -> bool {
        match self {
            Self::Here(_) => true,
            Self::Elsewhere(_, noted) => noted.place.is_some() && noted.place == place,
        }
    }
}

/// Has everything removed that exports left before the daemon started. Nothing has to wait for the
/// threads that do it.
pub(super) fn clear_at_start(store: &Store, data: &Path) -> Vec<JoinHandle<()>> {
    let instances = data.join("instances");
    let workers = on_its_own(move || cm_instance::clear_worker_leftovers(&instances));
    let found = find(&staging(data));
    if found.is_empty() {
        return workers.into_iter().collect();
    }
    // Without them the places are looked for where they were.
    let known = store.disk_locations().unwrap_or_default();
    let mut clearing = in_background(found, move |leftover| leftover.clear(&known));
    clearing.extend(workers);
    clearing
}

/// Blocks. Before an export of an account that has its disk in `place`, or in the data folder
/// without one: what takes room from it goes first, and the rest meanwhile, on the threads
/// returned. No other export runs.
pub(super) fn make_room(
    staging: &Path,
    place: Option<&DiskLocation>,
    known: Vec<DiskLocationRecord>,
) -> Vec<JoinHandle<()>> {
    let place = place.map(|place| place.id);
    let (first, meanwhile): (Vec<_>, Vec<_>) = find(staging)
        .into_iter()
        .partition(|leftover| leftover.is_in_the_way(place));
    for leftover in first {
        leftover.clear(&known);
    }
    in_background(meanwhile, move |leftover| leftover.clear(&known))
}

/// Each has a thread of its own: a disk that does not answer holds up neither the others nor the
/// caller, and the daemon can end without it.
fn in_background(
    leftovers: Vec<Leftover>,
    clear: impl Fn(&Leftover) + Clone + Send + 'static,
) -> Vec<JoinHandle<()>> {
    leftovers
        .into_iter()
        .filter_map(|leftover| {
            let clear = clear.clone();
            on_its_own(move || clear(&leftover))
        })
        .collect()
}

fn on_its_own(clear: impl FnOnce() + Send + 'static) -> Option<JoinHandle<()>> {
    thread::Builder::new()
        .name("export-leftovers".to_owned())
        .spawn(clear)
        .ok()
}

/// By the data folder alone: no other disk is looked at, or woken up, without a reason.
fn find(staging: &Path) -> Vec<Leftover> {
    let Ok(entries) = fs::read_dir(staging) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| recognize(entry.ok()?.path()))
        .collect()
}

fn recognize(path: PathBuf) -> Option<Leftover> {
    let name = path.file_name()?.to_str()?;
    if name.starts_with(FOLDER) || name.starts_with(OLD_FOLDER) {
        return Some(Leftover::Here(path));
    }
    if !name.ends_with(".json") {
        return None;
    }
    match serde_json::from_slice::<Noted>(&fs::read(&path).ok()?) {
        Ok(noted) if noted.format == FORMAT => Some(Leftover::Elsewhere(path, noted)),
        // Another version's.
        Ok(_) => None,
        Err(error) => {
            // Never finished, so its export had not made a folder yet.
            if !error.is_data() {
                remove_note(&path);
            }
            None
        }
    }
}

fn is_gone(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

fn remove(folder: &Path) {
    let removed = files::directory(folder).and_then(|()| {
        files::when_released(|| fs::remove_dir_all(folder)).map_err(ArchiveError::from)
    });
    tell(folder, removed);
}

/// Removes an account copy that was never finished. `false` where its name is something else's
/// by now, a folder's or a link's: that is not ours, and stays.
fn remove_unfinished(file: &Path) -> bool {
    let removed = match fs::symlink_metadata(file) {
        Ok(found) if !found.is_file() => return false,
        Ok(_) => files::when_released(|| fs::remove_file(file)),
        Err(error) => Err(error),
    };
    tell(file, removed.map_err(ArchiveError::from));
    true
}

fn tell(left: &Path, removed: Result<()>) {
    match removed {
        Ok(()) => tracing::info!("removed what an account export that was cut short had left"),
        // It was never made, or someone else removed it.
        Err(_) if is_gone(left) => {}
        Err(error) => {
            tracing::warn!(error = %Chain(&error), "could not remove what an account export left behind");
        }
    }
}

fn remove_note(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(error = %Chain(&error), "could not remove the note about an account export");
    }
}

#[cfg(test)]
#[path = "leftovers_tests.rs"]
mod tests;
