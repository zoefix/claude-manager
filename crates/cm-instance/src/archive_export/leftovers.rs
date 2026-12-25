//! What private workers left in `instances/` because their daemon was killed, or crashed, while
//! they ran: a few GB each time, which nothing else would ever remove. An account's folder is
//! never touched, nor one that another daemon is at work in; what leaves any doubt stays.

use std::fs;
use std::io;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use uuid::Uuid;

use super::cleanup::Folder;
use crate::instance_dir::InstanceDir;

/// How long the Linux of a daemon that is gone may take to end, and Windows to let go of its files.
const PATIENCE: Duration = Duration::from_secs(30);

/// Blocks, for a while when the Linux of one is only just ending. For the start of the daemon; what
/// it leaves goes before the next worker starts.
pub fn clear_worker_leftovers(instances: &Path) {
    clear(instances, PATIENCE);
}

/// Blocks. What cannot be removed within `patience` stays for the next time.
pub(crate) fn clear(instances: &Path, patience: Duration) {
    let Ok(entries) = fs::read_dir(instances) else {
        return;
    };
    // All of them first: some file systems skip entries while others are being removed.
    for entry in entries.flatten().collect::<Vec<_>>() {
        let name = entry.file_name();
        let Some(worker) = name.to_str().and_then(worker_named) else {
            continue;
        };
        let dir = InstanceDir::new(instances, worker);
        let folder = dir.root().display();
        match clear_folder(worker, &dir, patience) {
            Ok(true) => {
                tracing::info!(%folder, "removed what a private worker that was cut short had left");
            }
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(%folder, %error, "cannot remove what a private worker left behind yet");
            }
        }
    }
}

/// The folder's name as `InstanceDir` writes it, and no other spelling of the same id.
fn worker_named(name: &str) -> Option<Uuid> {
    let id = Uuid::parse_str(name).ok()?;
    (id.to_string() == name).then_some(id)
}

/// Whether the folder was one to remove, and is gone.
fn clear_folder(worker: Uuid, dir: &InstanceDir, patience: Duration) -> io::Result<bool> {
    let Some(folder) = Folder::left_by(worker, dir)? else {
        return Ok(false);
    };
    let deadline = Instant::now() + patience;
    while is_running(dir)? {
        if Instant::now() >= deadline {
            let folder = dir.root().display();
            tracing::info!(%folder, "the Linux of a private worker that was cut short still runs");
            return Ok(false);
        }
        sleep(Duration::from_millis(100));
    }
    folder.remove(deadline.saturating_duration_since(Instant::now()))?;
    Ok(true)
}

/// Whether the worker's Linux still has its disk, which it may for a moment after its daemon.
fn is_running(dir: &InstanceDir) -> io::Result<bool> {
    match cm_vm::disk::hold_disk(&dir.vm()) {
        Ok(hold) => Ok(hold.is_none()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
#[path = "leftovers_tests.rs"]
mod tests;
