use cm_instance::testing::disk_location;

use super::*;

/// Accounts' files in a data folder, and another disk beside it.
struct Computer {
    _dir: tempfile::TempDir,
    accounts: PathBuf,
    disk: PathBuf,
}

impl Computer {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let accounts = root.join("instances");
        cm_platform::create_private_dir(&accounts).unwrap();
        let disk = root.join("Disk");
        std::fs::create_dir(&disk).unwrap();
        Self {
            _dir: dir,
            accounts,
            disk,
        }
    }

    fn own_folders(&self, disks: &[&Path]) -> OwnFolders {
        let disks = disks.iter().map(|&disk| disk.to_owned()).collect();
        OwnFolders::new(self.accounts.clone(), disks)
    }
}

#[test]
fn a_copy_is_saved_anywhere_but_among_accounts_files() {
    let computer = Computer::new();
    let place = disk_location(&computer.disk).root;
    let own = computer.own_folders(&[&place]);
    let account = computer.accounts.join("account");
    for among in [
        computer.accounts.clone(),
        account,
        place.clone(),
        place.join("account"),
    ] {
        assert!(matches!(
            own.refuse(&among.join("copy.cmaccount")),
            Err(ArchiveError::AmongDisks)
        ));
    }
    let similar = computer.disk.join("Claude Manager Linux 2");
    let ordinary = computer.accounts.with_file_name("Documents");
    for elsewhere in [&computer.disk, &similar, &ordinary] {
        own.refuse(&elsewhere.join("copy.cmaccount")).unwrap();
    }
}

#[test]
fn a_known_folder_for_disks_is_refused_by_its_path_alone() {
    let computer = Computer::new();
    // Its disk is away, so nothing there says what the folder is.
    let away = computer.disk.join("Away").join("Claude Manager Linux");
    let own = computer.own_folders(&[&away]);
    let otherwise_spelled = computer.disk.join("AWAY").join("claude manager linux");
    for among in [away, otherwise_spelled] {
        assert!(matches!(
            own.refuse(&among.join("copy.cmaccount")),
            Err(ArchiveError::AmongDisks)
        ));
    }
}

#[test]
fn a_folder_for_disks_that_is_not_known_here_is_refused_too() {
    let computer = Computer::new();
    // Another computer's, or one whose disk now has another path.
    let place = disk_location(&computer.disk).root;
    let own = computer.own_folders(&[]);
    let account = place.join("account");
    cm_platform::create_private_dir(&account).unwrap();
    for among in [&place, &account] {
        assert!(matches!(
            own.refuse(&among.join("copy.cmaccount")),
            Err(ArchiveError::AmongDisks)
        ));
    }
    own.refuse(&computer.disk.join("copy.cmaccount")).unwrap();
}
