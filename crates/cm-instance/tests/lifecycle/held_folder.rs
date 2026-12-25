//! The folder of a private Linux that cannot be removed when its work is over, as while another
//! program has a file of it open on Windows: the work counts for what it was, and the folder goes
//! the next time.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use cm_instance::{ExportFound, InstanceError, clear_worker_leftovers};
use tokio_util::sync::CancellationToken;

use crate::boot::of_the_kind_made_now;
use crate::fixture::Fixture;

/// A folder in that of the private Linux which cannot be emptied, until this is dropped.
struct Held(PathBuf);

impl Held {
    fn beside(account: &Path) -> Self {
        let worker = fs::read_dir(account.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|folder| folder != account)
            .expect("the private Linux has a folder");
        let held = worker.join("held");
        fs::create_dir(&held).unwrap();
        fs::write(held.join("file"), b"in use").unwrap();
        fs::set_permissions(&held, Permissions::from_mode(0o500)).unwrap();
        Self(held)
    }

    /// The folder of the private Linux is still there, and goes once nothing holds it.
    fn goes_the_next_time(self, account: &Path) {
        let instances = account.parent().unwrap();
        let worker = self.0.parent().unwrap().to_owned();
        assert_eq!(fs::read_dir(instances).unwrap().count(), 2);
        assert!(self.0.join("file").exists());
        drop(self);
        clear_worker_leftovers(instances);
        assert!(!worker.exists());
        assert!(account.join("instance.json").exists());
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, Permissions::from_mode(0o700));
    }
}

#[tokio::test]
async fn a_new_account_is_there_though_the_folder_stays() {
    let fixture = Fixture::with(of_the_kind_made_now);
    let account = fixture.instance_dir();
    // Time to get at the folder before the private Linux is done.
    fixture.hypervisor.behavior.lock().unwrap().ssh_delay = Duration::from_secs(2);
    let hold = async {
        fixture.first_vm_after_some_tries().await;
        Held::beside(&account)
    };
    let (made, held) = tokio::join!(fixture.runtime.create(), hold);

    made.unwrap();
    held.goes_the_next_time(&account);
    fixture.runtime.ensure_ready().await.unwrap();
}

#[tokio::test]
async fn an_export_says_what_went_wrong_though_the_folder_stays() {
    let fixture = Fixture::new().created().await;
    let account = fixture.instance_dir();
    let workspace = fixture.root.join("workspace");
    fs::create_dir(&workspace).unwrap();
    let held = Mutex::new(None);
    // Asked while the private Linux runs.
    let refuse = |_: ExportFound<'_>| {
        *held.lock().unwrap() = Some(Held::beside(&account));
        false
    };
    let result = fixture
        .runtime
        .export_disk_without_sessions(workspace, &CancellationToken::new(), None, &refuse)
        .await;

    assert!(
        matches!(result, Err(InstanceError::CopyRestricted)),
        "{result:?}"
    );
    let held = held.into_inner().unwrap().unwrap();
    held.goes_the_next_time(&account);
}
