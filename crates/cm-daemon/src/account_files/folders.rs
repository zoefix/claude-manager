//! Folders in an account's own folder that go while the account stays.

use std::path::Path;

use cm_model::InstanceId;
use cm_proto::ApiError;
use jiff::Timestamp;

use super::trash;
use crate::daemon::Daemon;
use crate::errors::{api, internal};
use crate::folder_move::rename_when_free;
use crate::handlers::instances::erase;

/// Takes the folders called `names` out of the account's, in that order, and erases them. They
/// are out of the way by the time this answers. One that is not there is gone already. Nothing of
/// the daemon's may keep a file in them open meanwhile.
pub(crate) async fn erase_folders(
    daemon: &Daemon,
    id: InstanceId,
    names: &'static [&'static str],
) -> Result<(), ApiError> {
    let account = daemon.paths.instance_dir(id);
    let name = trash::name(id, Timestamp::now());
    let trashed = daemon.paths.trash_dir().join(name);
    tokio::task::spawn_blocking(move || {
        let taken = take_out(&account, &trashed, names);
        // Those before one that could not go are to be erased as well.
        tokio::task::spawn_blocking(move || erase(&trashed));
        taken
    })
    .await
    .map_err(api)?
    .map_err(|error| internal("could not take an account's folder away", &error))
}

fn take_out(account: &Path, trashed: &Path, names: &[&str]) -> std::io::Result<()> {
    std::fs::create_dir(trashed)?;
    for name in names {
        match rename_when_free(&account.join(name), &trashed.join(name)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_named_goes() {
        let dir = tempfile::tempdir().unwrap();
        let (account, trashed) = (dir.path().join("account"), dir.path().join("trashed"));
        for folder in ["conversations/-Users-me-app", "attachments"] {
            std::fs::create_dir_all(account.join(folder)).unwrap();
        }
        take_out(&account, &trashed, &["never-made", "conversations"]).unwrap();
        assert!(trashed.join("conversations/-Users-me-app").is_dir());
        assert!(!account.join("conversations").exists());
        assert!(account.join("attachments").is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn of_a_link_only_the_link_goes() {
        let dir = tempfile::tempdir().unwrap();
        let (account, trashed) = (dir.path().join("account"), dir.path().join("trashed"));
        let elsewhere = dir.path().join("elsewhere");
        for folder in [&account, &elsewhere] {
            std::fs::create_dir(folder).unwrap();
        }
        std::fs::write(elsewhere.join("kept.jsonl"), "{}").unwrap();
        std::os::unix::fs::symlink(&elsewhere, account.join("conversations")).unwrap();
        take_out(&account, &trashed, &["conversations"]).unwrap();
        erase(&trashed);
        assert!(!trashed.exists());
        assert!(elsewhere.join("kept.jsonl").is_file());
    }
}
