//! What holds on both systems; each system's own rules are tested beside them.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use cm_model::Profile;
use tempfile::TempDir;

use super::*;
use crate::without_verbatim_prefix;

const ROOMY: u64 = 1 << 40;

/// Stands in for the disk under a test's folder, whatever that really is.
#[cfg(target_os = "linux")]
pub(super) fn disk(available_bytes: u64) -> impl Fn(&fs::File) -> io::Result<system::Disk> {
    move |folder| {
        Ok(system::Disk {
            available_bytes,
            ..system::volume(folder)?
        })
    }
}

#[cfg(target_os = "macos")]
pub(super) fn disk(available_bytes: u64) -> impl Fn(&fs::File) -> io::Result<crate::MountedVolume> {
    move |folder| {
        Ok(crate::MountedVolume {
            file_system: "apfs".to_owned(),
            available_bytes,
            is_local: true,
            is_read_only: false,
            ..system::volume(folder)?
        })
    }
}

#[cfg(windows)]
pub(super) fn disk(available_bytes: u64) -> impl Fn(&str) -> io::Result<system::Drive> {
    move |drive| {
        Ok(system::Drive {
            available_bytes,
            ..system::volume(drive)?
        })
    }
}

/// An empty folder to choose, spelled as the system does.
pub(super) fn chosen() -> (TempDir, PathBuf) {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("disk");
    fs::create_dir(&folder).unwrap();
    let folder = without_verbatim_prefix(&fs::canonicalize(&folder).unwrap());
    (dir, folder)
}

pub(super) fn rules() -> DiskFolderRules {
    DiskFolderRules {
        profile: Profile::Prod,
        own: Vec::new(),
        shared: Vec::new(),
        needed_bytes: None,
    }
}

/// Every file and folder under `folder`, with the files' contents.
fn contents(folder: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_owned()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path.clone());
                found.push((path, None));
            } else {
                let text = fs::read(&path).unwrap();
                found.push((path, Some(text)));
            }
        }
    }
    found.sort();
    found
}

/// The reason `folder` is refused, once it is sure that neither looking nor trying to make a
/// location changed anything there.
fn refusal(folder: &Path, rules: &DiskFolderRules) -> DiskFolderRefusal {
    let before = contents(folder.parent().unwrap());
    let looked = inspect(folder, rules, &disk(ROOMY)).err().unwrap();
    let tried = prepare(folder, rules, &disk(ROOMY)).err().unwrap();
    assert_eq!(looked.code(), tried.code());
    assert_eq!(looked.path(), tried.path());
    assert_eq!(contents(folder.parent().unwrap()), before);
    looked
}

fn existing(folder: &Path, rules: &DiskFolderRules) -> Option<Uuid> {
    match inspect(folder, rules, &disk(ROOMY)).unwrap().found {
        Found::Location(id) => Some(id),
        Found::Nothing | Found::Unfinished => None,
    }
}

#[test]
fn a_folder_that_qualifies_gets_a_private_location_that_is_found_again() {
    let (_dir, folder) = chosen();
    assert_eq!(existing(&folder, &rules()), None);
    assert_eq!(contents(&folder), []);

    let made = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
    assert!(made.is_new);
    assert_eq!(made.root, folder.join("Claude Manager Linux"));
    let marker = DiskLocationMarker {
        id: made.id,
        profile: Profile::Prod,
    };
    // Reading demands a folder and a marker nobody else can open.
    assert_eq!(read_disk_location(&made.root).unwrap(), marker);
    let text = fs::read_to_string(made.root.join("location.json")).unwrap();
    assert_eq!(
        text,
        format!(r#"{{"format":1,"id":"{}","profile":"prod"}}"#, made.id)
    );

    assert_eq!(existing(&folder, &rules()), Some(made.id));
    let before = contents(&folder);
    let again = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
    assert_eq!((again.id, again.is_new), (made.id, false));
    assert_eq!(again.root, made.root);
    assert_eq!(contents(&folder), before);
}

#[test]
fn choosing_the_location_itself_means_the_folder_it_is_in() {
    let (_dir, folder) = chosen();
    let made = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
    assert_eq!(existing(&made.root, &rules()), Some(made.id));
    let again = prepare(&made.root, &rules(), &disk(ROOMY)).unwrap();
    assert_eq!((again.id, again.root), (made.id, made.root));
}

#[test]
fn development_and_production_locations_stand_side_by_side() {
    let (_dir, folder) = chosen();
    let dev = DiskFolderRules {
        profile: Profile::Dev,
        ..rules()
    };
    let production = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
    let development = prepare(&folder, &dev, &disk(ROOMY)).unwrap();
    assert_eq!(development.root, folder.join("Claude Manager Linux (dev)"));
    assert_ne!(development.id, production.id);
    assert_eq!(
        read_disk_location(&development.root).unwrap().profile,
        Profile::Dev
    );

    // One build's location is no place for the other's.
    let refused = refusal(&development.root, &rules());
    assert_eq!(refused.code(), "own_folder");
    assert_eq!(refused.path(), development.root);
}

#[test]
fn a_folder_that_only_has_the_name_is_taken_and_left_as_it_is() {
    let marker = |text: &str| {
        let (dir, folder) = chosen();
        let root = folder.join("Claude Manager Linux");
        crate::create_private_dir_new(&root).unwrap();
        fs::write(root.join("location.json"), text).unwrap();
        (dir, folder)
    };
    let id = Uuid::new_v4();
    for text in [
        String::new(),
        "not a marker".to_owned(),
        format!(r#"{{"format":2,"id":"{id}","profile":"prod"}}"#),
        format!(r#"{{"format":1,"id":"{id}","profile":"dev"}}"#),
        format!(r#"{{"format":1,"id":"{id}"}}"#),
        r#"{"format":1,"id":"x","profile":"prod"}"#.to_owned(),
        format!(
            r#"{{"format":1,"id":"{id}","profile":"prod"}}{}"#,
            " ".repeat(5000)
        ),
    ] {
        let (_dir, folder) = marker(&text);
        let refused = refusal(&folder, &rules());
        assert_eq!(refused.code(), "taken", "{text}");
        assert_eq!(refused.path(), folder.join("Claude Manager Linux"));
    }

    // Someone's own folder, and a file, by the same name.
    let (_dir, folder) = chosen();
    let root = folder.join("Claude Manager Linux");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("notes.txt"), "mine").unwrap();
    assert_eq!(refusal(&folder, &rules()).code(), "taken");
    assert_eq!(refusal(&root, &rules()).code(), "taken");
    let (_dir, folder) = chosen();
    fs::write(folder.join("Claude Manager Linux"), "a file").unwrap();
    assert_eq!(refusal(&folder, &rules()).code(), "taken");
}

#[test]
fn a_marker_of_a_later_version_may_say_more() {
    let (_dir, folder) = chosen();
    let root = folder.join("Claude Manager Linux");
    crate::create_private_dir_new(&root).unwrap();
    let id = Uuid::new_v4();
    fs::write(
        root.join("location.json"),
        format!(r#"{{"format":1,"id":"{id}","profile":"prod","note":"later"}}"#),
    )
    .unwrap();
    assert_eq!(existing(&folder, &rules()), Some(id));
}

#[test]
fn a_location_whose_making_was_cut_short_is_made_anew() {
    let left_behind: [&[&str]; 3] = [
        &[],
        &["location.json.tmp"],
        // Finder has shown the folder since.
        &["location.json.tmp", ".DS_Store"],
    ];
    for names in left_behind {
        let (_dir, folder) = chosen();
        let root = folder.join("Claude Manager Linux");
        crate::create_private_dir_new(&root).unwrap();
        for name in names {
            fs::write(root.join(name), r#"{"format":1,"#).unwrap();
        }
        assert_eq!(existing(&folder, &rules()), None);
        let made = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
        assert!(made.is_new);
        assert_eq!(read_disk_location(&root).unwrap().id, made.id);
        assert!(!root.join("location.json.tmp").exists());
    }
}

#[test]
fn a_location_asked_for_twice_at_once_is_made_once() {
    let (_dir, folder) = chosen();
    let made: Vec<PreparedDiskLocation> = thread::scope(|scope| {
        let making: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| prepare(&folder, &rules(), &disk(ROOMY)).unwrap()))
            .collect();
        making.into_iter().map(|one| one.join().unwrap()).collect()
    });
    assert_eq!(made.iter().filter(|one| one.is_new).count(), 1);
    assert!(made.iter().all(|one| one.id == made[0].id));
}

#[test]
fn claude_managers_own_folders_and_what_is_in_them_are_refused() {
    let (_dir, folder) = chosen();
    let inside = folder.join("instances/one");
    fs::create_dir_all(&inside).unwrap();
    let own = DiskFolderRules {
        own: vec![folder.clone()],
        ..rules()
    };
    for path in [&folder, &inside] {
        let refused = refusal(path, &own);
        assert_eq!(refused.code(), "own_folder");
        assert_eq!(refused.path(), folder);
    }
    // Only beside one.
    let beside = DiskFolderRules {
        own: vec![folder.join("other")],
        ..rules()
    };
    assert_eq!(existing(&folder, &beside), None);
}

#[test]
fn an_accounts_folder_in_a_location_is_claude_managers_own() {
    let (_dir, folder) = chosen();
    let made = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
    let account = made.root.join("0192f0c1-2d3e-7a4b-8c5d-6e7f8091a2b3");
    fs::create_dir(&account).unwrap();
    let is_refused = || {
        let refused = refusal(&account, &rules());
        assert_eq!(refused.code(), "own_folder");
        assert_eq!(refused.path(), made.root);
    };
    is_refused();
    // Also while nobody can read its marker.
    for text in ["", r#"{"format":2}"#] {
        fs::write(made.root.join("location.json"), text).unwrap();
        is_refused();
    }
}

#[test]
fn what_an_account_can_see_is_refused_and_named() {
    let (_dir, folder) = chosen();
    let project = folder.join("project");
    fs::create_dir(&project).unwrap();
    let sharing = |shared: PathBuf| DiskFolderRules {
        shared: vec![folder.join("elsewhere"), shared],
        ..rules()
    };
    for path in [&folder, &project] {
        let refused = refusal(path, &sharing(folder.clone()));
        assert_eq!(refused.code(), "shared");
        assert_eq!(refused.path(), folder);
    }
    // Shared from inside a location that went unnoticed.
    let within = folder.join("Claude Manager Linux").join("one");
    assert_eq!(refusal(&folder, &sharing(within)).code(), "shared");
    // A folder beside the location shows nothing of it.
    assert_eq!(existing(&folder, &sharing(project)), None);
}

#[test]
fn what_goes_in_needs_its_room_and_a_gibibyte_more() {
    let (_dir, folder) = chosen();
    let needing = |needed_bytes| DiskFolderRules {
        needed_bytes,
        ..rules()
    };
    let gibibyte = 1 << 30;
    let available = 5 * gibibyte;
    let refused = inspect(&folder, &needing(Some(4 * gibibyte + 1)), &disk(available))
        .err()
        .unwrap();
    assert_eq!(refused.code(), "not_enough_space");
    let DiskFolderRefusal::NotEnoughSpace {
        needed, available, ..
    } = refused
    else {
        panic!("{refused:?}");
    };
    assert_eq!((needed, available), (5 * gibibyte + 1, 5 * gibibyte));
    assert!(inspect(&folder, &needing(Some(4 * gibibyte)), &disk(available)).is_ok());
    assert!(inspect(&folder, &needing(None), &disk(0)).is_ok());
    assert!(inspect(&folder, &needing(Some(u64::MAX)), &disk(available)).is_err());
}

#[test]
fn paths_that_lead_to_no_folder_are_told_apart() {
    let (_dir, folder) = chosen();
    let file = folder.join("file");
    fs::write(&file, "x").unwrap();
    for (path, code) in [
        (folder.join("gone"), "missing"),
        (file, "not_a_folder"),
        (PathBuf::from("disk"), "not_local_path"),
        (folder.join("line\nbreak"), "unusable_name"),
    ] {
        let refused = inspect(&path, &rules(), &disk(ROOMY)).err().unwrap();
        assert_eq!(refused.code(), code, "{refused:?}");
        assert_eq!(refused.path(), path);
    }
}

#[test]
fn a_location_too_deep_for_its_files_is_refused() {
    let (_dir, folder) = chosen();
    let (length, depth) = if cfg!(windows) { (140, 1) } else { (220, 4) };
    let deep = (0..depth).fold(folder, |deep, _| deep.join("a".repeat(length)));
    fs::create_dir_all(&deep).unwrap();
    let refused = inspect(&deep, &rules(), &disk(ROOMY)).err().unwrap();
    assert_eq!(refused.code(), "path_too_long");
    assert_eq!(refused.path(), deep.join("Claude Manager Linux"));
}

#[test]
fn a_real_folder_is_checked_with_the_facts_of_its_disk() {
    let (_dir, folder) = chosen();
    let checked = check_disk_folder(&folder, &rules()).unwrap();
    assert_eq!(checked.root, folder.join("Claude Manager Linux"));
    assert_eq!(checked.existing, None);
    #[cfg(target_os = "linux")]
    let mount_point = crate::volume_info(&folder).unwrap().mount_point;
    #[cfg(target_os = "macos")]
    let mount_point = crate::volume_space(&folder).unwrap().mount_point;
    #[cfg(windows)]
    let mount_point = PathBuf::from(&folder.to_str().unwrap()[..3]);
    assert_eq!(checked.mount_point, mount_point);
    assert!(checked.available_bytes > 0, "{checked:?}");
    // A test told to work on another disk finds that one there, on a Mac.
    let is_elsewhere = mount_point.starts_with("/Volumes");
    assert_eq!(checked.is_external, is_elsewhere, "{checked:?}");
    let made = prepare_disk_location(&folder, &rules()).unwrap();
    let checked = check_disk_folder(&folder, &rules()).unwrap();
    assert_eq!(checked.existing, Some(made.id));
}

#[test]
fn the_data_logs_caches_and_program_are_own_folders() {
    let (_dir, folder) = chosen();
    let paths = Paths::with_root(Profile::Dev, folder.clone());
    let own = own_disk_folders(&paths);
    for expected in [paths.data_dir(), paths.log_dir(), paths.cache_dir()] {
        assert!(own.iter().any(|own| own == expected), "{own:?}");
    }
    let program = fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
    let program = without_verbatim_prefix(program.parent().unwrap());
    assert!(own.contains(&program), "{own:?}");
}
