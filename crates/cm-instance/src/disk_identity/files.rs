use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use cm_vm::seed::{GuestBridge, GuestNetwork, GuestUser, SeedConfig, SeedKeys};
use cm_vm::{MacAddress, NicSpec, ShareKey, ShareSet, SharedDir, VmSpec, disk};

use crate::archive_export::cleanup::Worker;
use crate::archive_export::leftovers;
use crate::error::{InstanceError, Result};
use crate::instance_dir::InstanceDir;

/// More than the creation marker says.
const MARKER_LIMIT: u64 = 64;

pub(super) struct Inputs {
    pub base_image: PathBuf,
    /// The account whose new disk this is.
    pub dir: InstanceDir,
    pub user: GuestUser,
    pub bridge: Option<GuestBridge>,
}

pub(super) struct Target {
    file: File,
    identity: (u64, u64),
    size: u64,
}

impl Target {
    pub(super) fn verify(&self, dir: &InstanceDir) -> Result<()> {
        check_new_account(dir)?;
        let current = open(&dir.disk(), true)?;
        let unchanged = (|| -> io::Result<bool> {
            Ok(cm_platform::file_identity(&self.file)? == self.identity
                && cm_platform::file_identity(&current)? == self.identity
                && self.file.metadata()?.len() == self.size
                && current.metadata()?.len() == self.size)
        })()
        .map_err(InstanceError::io("checking the initialized disk identity"))?;
        if !unchanged {
            return Err(super::failed(
                "the initialized disk was replaced or resized",
            ));
        }
        self.file
            .sync_all()
            .map_err(InstanceError::io("flushing the initialized disk"))
    }
}

pub(super) struct Plan {
    pub target: Target,
    pub base: Base,
    pub user: GuestUser,
    pub auth: cm_guest::GuestAuth,
    pub spec: VmSpec,
    pub worker: Worker,
}

pub(super) struct Base {
    path: PathBuf,
    file: File,
    identity: (u64, u64),
    size: u64,
    modified: SystemTime,
}

impl Base {
    pub(super) fn verify(&self) -> Result<()> {
        let current = open(&self.path, false)?;
        let unchanged = (|| -> io::Result<bool> {
            Ok(cm_platform::file_identity(&current)? == self.identity
                && cm_platform::file_identity(&self.file)? == self.identity
                && self.file.metadata()?.len() == self.size
                && self.file.metadata()?.modified()? == self.modified)
        })()
        .map_err(InstanceError::io("verifying the initializer base image"))?;
        if !unchanged {
            return Err(super::failed("the initializer base image changed"));
        }
        Ok(())
    }
}

pub(super) fn prepare(inputs: Inputs) -> Result<Plan> {
    let instances = inputs
        .dir
        .root()
        .parent()
        .ok_or_else(|| super::failed("invalid new account directory"))?;
    let instances = canonical_directory(instances)?;
    let target_directory = check_new_account(&inputs.dir)?;
    let file = open(&inputs.dir.disk(), true)?;
    let size = file
        .metadata()
        .map_err(InstanceError::io("checking the new disk size"))?
        .len();
    let maximum = u64::from(cm_model::Resources::DISK_GIB.1) << 30;
    if !(4 << 20..=maximum).contains(&size) || !size.is_multiple_of(512) {
        return Err(super::failed("invalid new disk size"));
    }
    let target = Target {
        identity: cm_platform::file_identity(&file)
            .map_err(InstanceError::io("recording the new disk identity"))?,
        file,
        size,
    };
    leftovers::clear(&instances, Duration::ZERO);
    let worker = Worker::create(&instances)?;
    let (id, directory) = (worker.id(), worker.dir().clone());
    directory.create_private_dirs()?;
    let base_file = open(&inputs.base_image, false)?;
    let base = (|| -> io::Result<Base> {
        Ok(Base {
            identity: cm_platform::file_identity(&base_file)?,
            size: base_file.metadata()?.len(),
            modified: base_file.metadata()?.modified()?,
            path: inputs.base_image.clone(),
            file: base_file,
        })
    })()
    .map_err(InstanceError::io("checking the initializer base image"))?;
    if base.identity == target.identity {
        return Err(super::failed("the initializer base is the new disk"));
    }
    disk::create_instance_disk(
        &inputs.base_image,
        &directory.disk(),
        base.size.max(8 << 30),
    )?;
    let keys = cm_guest::keys::create_instance_keys(&directory.keys())?;
    let seed = SeedConfig {
        instance_id: id,
        hostname: "disk-initializer".into(),
        user: inputs.user.clone(),
        mac: MacAddress::for_instance(&id.to_string()),
        network: GuestNetwork::default(),
        keys: SeedKeys {
            authorized_key: keys.client_public,
            host_private_key: keys.host_private,
            host_public_key: keys.host_public,
        },
        timezone: "Etc/UTC".into(),
    };
    cm_vm::seed::write_seed_with_bridge(&seed, &directory.seed(), inputs.bridge.as_ref())?;
    let auth = cm_guest::keys::load_guest_auth(&directory.keys(), &inputs.user.name)?;
    let mut shares = ShareSet::default();
    shares.0.insert(
        ShareKey::new("disk-identity").map_err(|_| super::failed("invalid initializer share"))?,
        SharedDir {
            host_path: target_directory,
            read_only: false,
            conversations: None,
        },
    );
    let spec = VmSpec {
        id: id.to_string(),
        cpus: 2,
        memory_mib: 2048,
        root_disk: directory.disk(),
        seed_disk: directory.seed(),
        nics: vec![NicSpec {
            mac: seed.mac,
            mtu: NicSpec::DEFAULT_MTU,
        }],
        shares,
        state_dir: directory.vm(),
        guest_owner: cm_vm::GuestOwner {
            uid: inputs.user.uid,
            gid: inputs.user.gid,
        },
        hardware: None,
        hidden: Vec::new(),
        seed_identity: None,
    };
    Ok(Plan {
        target,
        base,
        user: inputs.user,
        auth,
        spec,
        worker,
    })
}

fn canonical_directory(path: &Path) -> Result<PathBuf> {
    cm_platform::check_owned_directory(path)
        .map_err(InstanceError::io("checking the disk initializer directory"))?;
    let canonical = path.canonicalize().map_err(InstanceError::io(
        "resolving the disk initializer directory",
    ))?;
    #[cfg(windows)]
    let same = cm_platform::without_verbatim_prefix(&canonical)
        == cm_platform::without_verbatim_prefix(path);
    #[cfg(not(windows))]
    let same = canonical == path;
    if !same {
        return Err(super::failed("initializer directories must be canonical"));
    }
    Ok(canonical)
}

/// The canonical folder of the new disk. It is the account's own in the data folder or in the
/// disk's location, as `InstanceDir` builds it, and no link leads elsewhere on the way.
fn check_new_account(dir: &InstanceDir) -> Result<PathBuf> {
    dir.check_location()?;
    let directory = canonical_directory(&dir.vm())?;
    canonical_directory(dir.root())?;
    match std::fs::symlink_metadata(dir.record()) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(InstanceError::io("checking the new account record")(error)),
        Ok(_) => return Err(super::failed("existing disks cannot be reinitialized")),
    }
    let mut marker = Vec::new();
    open(&dir.creating_marker(), false)?
        .take(MARKER_LIMIT)
        .read_to_end(&mut marker)
        .map_err(InstanceError::io("checking the creation marker"))?;
    if marker != dir.creating_marker_text().as_bytes() {
        return Err(super::failed("invalid creation marker"));
    }
    Ok(directory)
}

fn open(path: &Path, writable: bool) -> Result<File> {
    open_inner(path, writable).map_err(InstanceError::io("opening a new disk safely"))
}

fn open_inner(path: &Path, writable: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(writable);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000).share_mode(3);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() || cm_platform::file_link_count(&file)? != 1 {
        return Err(io::Error::from(io::ErrorKind::PermissionDenied));
    }
    cm_platform::check_owned_file(&file)?;
    Ok(file)
}

#[cfg(test)]
#[path = "files/size_tests.rs"]
mod size_tests;

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    const ID: Uuid = Uuid::from_u128(42);

    /// An unfinished account, with its disk's folder in the data folder or in a location.
    fn new_account(is_elsewhere: bool) -> (tempfile::TempDir, InstanceDir) {
        let scratch = tempfile::tempdir().unwrap();
        let private = scratch.path().join("private");
        cm_platform::create_private_dir(&private).unwrap();
        let root = private.canonicalize().unwrap();
        let location = is_elsewhere.then(|| crate::testing::disk_location(&root));
        let dir = InstanceDir::new(&root.join("instances"), ID).at(location);
        dir.create_private_dirs().unwrap();
        std::fs::write(dir.creating_marker(), dir.creating_marker_text()).unwrap();
        (scratch, dir)
    }

    fn prepare_from(dir: &InstanceDir, base_image: &Path) -> Result<Plan> {
        prepare(Inputs {
            base_image: base_image.to_owned(),
            dir: dir.clone(),
            user: GuestUser::from_host("fixture", 1000, 1000, Path::new("/home/fixture")).unwrap(),
            bridge: None,
        })
    }

    fn assert_no_worker(dir: &InstanceDir) {
        let instances = dir.root().parent().unwrap();
        assert_eq!(std::fs::read_dir(instances).unwrap().count(), 1);
    }

    #[test]
    fn refuses_committed_accounts_and_linked_creation_markers() {
        let (_scratch, dir) = new_account(false);
        let (marker, kept) = (dir.creating_marker(), dir.root().join("marker"));
        assert!(check_new_account(&dir).is_ok());
        std::fs::write(dir.record(), b"{}").unwrap();
        assert!(check_new_account(&dir).is_err());
        std::fs::remove_file(dir.record()).unwrap();
        std::fs::write(&marker, b"another place").unwrap();
        assert!(check_new_account(&dir).is_err());
        std::fs::write(&marker, b"").unwrap();
        std::fs::rename(&marker, &kept).unwrap();
        assert!(check_new_account(&dir).is_err());
        std::fs::hard_link(&kept, &marker).unwrap();
        assert!(check_new_account(&dir).is_err());
        #[cfg(unix)]
        {
            std::fs::remove_file(&marker).unwrap();
            std::os::unix::fs::symlink("marker", &marker).unwrap();
            assert!(check_new_account(&dir).is_err());
        }
    }

    #[test]
    fn refuses_disk_replacement_resize_and_links() {
        for is_elsewhere in [false, true] {
            let (_scratch, dir) = new_account(is_elsewhere);
            let (path, original) = (dir.disk(), dir.vm().join("original"));
            let file = disk::create_sparse_disk(&path, 4 << 20).unwrap();
            let target = Target {
                identity: cm_platform::file_identity(&file).unwrap(),
                size: 4 << 20,
                file,
            };
            assert!(target.verify(&dir).is_ok());
            target.file.set_len(8 << 20).unwrap();
            assert!(target.verify(&dir).is_err());
            target.file.set_len(4 << 20).unwrap();
            std::fs::rename(&path, &original).unwrap();
            disk::create_sparse_disk(&path, 4 << 20).unwrap();
            assert!(target.verify(&dir).is_err());
            std::fs::remove_file(&path).unwrap();
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink("original", &path).unwrap();
                assert!(target.verify(&dir).is_err());
                std::fs::remove_file(&path).unwrap();
            }
            std::fs::hard_link(&original, &path).unwrap();
            assert!(target.verify(&dir).is_err());
        }
    }

    #[test]
    fn refuses_a_base_aliased_to_the_target() {
        for is_elsewhere in [false, true] {
            let (_scratch, dir) = new_account(is_elsewhere);
            disk::create_sparse_disk(&dir.disk(), 4 << 20).unwrap();
            let result = prepare_from(&dir, &dir.disk());
            assert!(matches!(result, Err(InstanceError::GuestCommand { .. })));
            assert_eq!(std::fs::metadata(dir.disk()).unwrap().len(), 4 << 20);
            assert_no_worker(&dir);
        }
    }

    #[cfg(unix)]
    #[test]
    fn refuses_folders_reached_through_a_link() {
        use std::os::unix::fs::symlink;

        use crate::DiskLocation;

        for is_elsewhere in [false, true] {
            let (scratch, dir) = new_account(is_elsewhere);
            let base = scratch.path().join("base.raw");
            disk::create_sparse_disk(&base, 4 << 20).unwrap();
            disk::create_sparse_disk(&dir.disk(), 4 << 20).unwrap();
            // To the folder that holds both the instance store and the location.
            let link = scratch.path().join("link");
            symlink(dir.root().ancestors().nth(2).unwrap(), &link).unwrap();
            let store = InstanceDir::new(&link.join("instances"), ID).at(dir.location().cloned());
            assert!(matches!(
                prepare_from(&store, &base),
                Err(InstanceError::GuestCommand { .. })
            ));
            // A location is not found through a link at all.
            if let Some(location) = dir.location().cloned() {
                let root = link.join(location.root.file_name().unwrap());
                let linked = dir.clone().at(Some(DiskLocation { root, ..location }));
                assert!(matches!(
                    prepare_from(&linked, &base),
                    Err(InstanceError::DiskLocationMissing { .. })
                ));
            }

            let elsewhere = scratch.path().join("elsewhere");
            std::fs::rename(dir.vm(), &elsewhere).unwrap();
            symlink(&elsewhere, dir.vm()).unwrap();
            assert!(prepare_from(&dir, &base).is_err());
            assert_no_worker(&dir);
        }
    }

    #[test]
    fn a_new_disk_in_a_location_is_refused_while_the_location_is_away() {
        let (scratch, dir) = new_account(true);
        let base = scratch.path().join("base.raw");
        disk::create_sparse_disk(&base, 4 << 20).unwrap();
        disk::create_sparse_disk(&dir.disk(), 4 << 20).unwrap();
        let found = check_new_account(&dir).unwrap();
        assert_eq!(cm_platform::without_verbatim_prefix(&found), dir.vm());
        let root = &dir.location().unwrap().root;
        std::fs::rename(root, scratch.path().join("away")).unwrap();
        assert!(matches!(
            prepare_from(&dir, &base),
            Err(InstanceError::DiskLocationMissing { .. })
        ));
        assert_no_worker(&dir);
        assert!(!root.exists());
    }
}
