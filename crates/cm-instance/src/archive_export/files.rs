use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use cm_vm::seed::{GuestNetwork, GuestUser, SeedConfig, SeedKeys};
use cm_vm::{MacAddress, NicSpec, ShareKey, ShareSet, SharedDir, VmSpec, disk};

use super::cleanup::Worker;
use super::diagnostic::at;
use super::leftovers;
use crate::error::{InstanceError, Result};
use crate::runtime::Inner;
use crate::store::InstanceRecord;

pub(super) struct Source {
    file: File,
    path: PathBuf,
    identity: (u64, u64),
    modified: SystemTime,
    pub size: u64,
}

impl Source {
    pub fn verify(&self) -> Result<()> {
        let current = open(&self.path)?;
        let unchanged = (|| -> io::Result<bool> {
            Ok(cm_platform::file_identity(&self.file)? == self.identity
                && cm_platform::file_identity(&current)? == self.identity
                && self.file.metadata()?.len() == self.size
                && self.file.metadata()?.modified()? == self.modified)
        })()
        .map_err(InstanceError::io("verifying the original source disk"))?;
        if !unchanged {
            return Err(super::failed("source disk changed during export"));
        }
        Ok(())
    }
}

pub(super) struct Plan {
    pub source: Source,
    pub output: PathBuf,
    output_file: File,
    pub original_home: String,
    pub user: GuestUser,
    pub auth: cm_guest::GuestAuth,
    pub spec: VmSpec,
    pub worker: Worker,
    pub room: super::space::Room,
}

impl Plan {
    pub(super) fn verify_output(&self) -> Result<()> {
        verify_output(&self.output_file, &self.output, self.source.size)
    }
}

fn verify_output(expected: &File, path: &Path, size: u64) -> Result<()> {
    let current = open(path)?;
    let matches = (|| -> io::Result<bool> {
        Ok(
            cm_platform::file_identity(expected)? == cm_platform::file_identity(&current)?
                && current.metadata()?.len() == size,
        )
    })()
    .map_err(InstanceError::io("verifying the exported disk identity"))?;
    if !matches {
        return Err(super::failed("exported disk was replaced or resized"));
    }
    Ok(())
}

pub(super) fn prepare(inner: &Inner, workspace: PathBuf) -> Result<Plan> {
    let canonical = workspace
        .canonicalize()
        .map_err(InstanceError::io("checking the export workspace"))?;
    #[cfg(windows)]
    let matches = cm_platform::without_verbatim_prefix(&canonical)
        == cm_platform::without_verbatim_prefix(&workspace);
    #[cfg(not(windows))]
    let matches = canonical == workspace;
    if !matches || !workspace.is_dir() {
        return Err(super::failed(
            "export workspace must be a private canonical directory",
        ));
    }
    let account = inner.dir();
    let record = at("load-record", InstanceRecord::load(&account.record()))?
        .ok_or(InstanceError::NotCreated)?;
    at("check-disk-location", account.check_location())?;
    let file = at("open-source", open(&account.disk()))?;
    let source = (|| -> io::Result<Source> {
        Ok(Source {
            identity: cm_platform::file_identity(&file)?,
            modified: file.metadata()?.modified()?,
            size: file.metadata()?.len(),
            path: account.disk(),
            file,
        })
    })()
    .map_err(InstanceError::io("reading the source disk identity"))?;
    let image = at("open-base-image", inner.images.current())?.ok_or(InstanceError::NoBaseImage)?;
    // The room they take may be what this export needs.
    leftovers::clear(&inner.paths.instances, Duration::ZERO);
    let worker = at("create-worker", Worker::create(&inner.paths.instances))?;
    let (id, dir) = (worker.id(), worker.dir().clone());
    at("prepare-worker-directories", dir.create_private_dirs())?;
    let input = workspace.join("input");
    let output = workspace.join("output");
    for path in [&input, &output] {
        at("prepare-share-directory", private_directory(path))?;
    }
    let output_path = output.join("disk.img");
    let output_file = at(
        "prepare-output",
        disk::create_sparse_disk(&output_path, source.size),
    )?;
    let room = super::space::Room::measure(
        &workspace,
        &inner.paths.instances,
        (&source.file, &source.path),
        &image.disk,
    );
    at("check-room", room.check())?;
    at(
        "clone-source",
        disk::create_instance_disk(&source.path, &input.join("disk.img"), source.size),
    )?;
    source.verify()?;
    at(
        "clone-base-image",
        disk::create_instance_disk(&image.disk, &dir.disk(), image.disk_size.max(8 << 30)),
    )?;
    let user = GuestUser::from_host(
        &inner.account.name,
        inner.account.uid,
        inner.account.gid,
        &inner.account.home,
    )?;
    let keys = at(
        "create-worker-keys",
        cm_guest::keys::create_instance_keys(&dir.keys()),
    )?;
    let seed = SeedConfig {
        instance_id: id,
        hostname: "export-worker".into(),
        user: user.clone(),
        mac: MacAddress::for_instance(&id.to_string()),
        network: GuestNetwork::default(),
        keys: SeedKeys {
            authorized_key: keys.client_public,
            host_private_key: keys.host_private,
            host_public_key: keys.host_public,
        },
        timezone: "Etc/UTC".into(),
    };
    let bridge = at("prepare-bridge-seed", inner.hypervisor.guest_bridge_seed())?;
    at(
        "write-worker-seed",
        cm_vm::seed::write_seed_with_bridge(&seed, &dir.seed(), bridge.as_ref()),
    )?;
    let auth = at(
        "load-worker-keys",
        cm_guest::keys::load_guest_auth(&dir.keys(), &user.name),
    )?;
    let mut shares = ShareSet::default();
    for (key, path, read_only) in [
        ("archive-input", input, true),
        ("archive-output", output.clone(), false),
    ] {
        shares.0.insert(
            ShareKey::new(key).map_err(|_| super::failed("invalid export share key"))?,
            SharedDir {
                host_path: path,
                read_only,
                conversations: None,
            },
        );
    }
    let spec = VmSpec {
        id: id.to_string(),
        cpus: 2,
        memory_mib: 2048,
        root_disk: dir.disk(),
        seed_disk: dir.seed(),
        state_dir: dir.vm(),
        shares,
        hardware: None,
        nics: vec![NicSpec {
            mac: seed.mac,
            mtu: NicSpec::DEFAULT_MTU,
        }],
        guest_owner: cm_vm::GuestOwner {
            uid: seed.user.uid,
            gid: seed.user.gid,
        },
        hidden: Vec::new(),
        seed_identity: None,
    };
    Ok(Plan {
        source,
        output: output_path,
        output_file,
        original_home: record.guest_user.home,
        user,
        auth,
        spec,
        worker,
        room,
    })
}

fn private_directory(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(path)
            .map_err(InstanceError::io("creating a private export directory"))?;
    }
    #[cfg(windows)]
    cm_platform::create_private_dir(path).map_err(|e| {
        InstanceError::io("protecting an export directory")(io::Error::other(e.to_string()))
    })?;
    Ok(())
}

pub(super) fn open(path: &Path) -> Result<File> {
    when_released(|| open_inner(path)).map_err(InstanceError::io("opening the source disk safely"))
}

/// A Linux that has just stopped, or a virus scan, may hold the disk for a moment on Windows.
#[cfg(windows)]
fn when_released<T>(mut attempt: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let started = std::time::Instant::now();
    loop {
        match attempt() {
            // ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION.
            Err(error)
                if matches!(error.raw_os_error(), Some(32 | 33))
                    && started.elapsed() < std::time::Duration::from_secs(5) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            result => return result,
        }
    }
}

#[cfg(not(windows))]
fn when_released<T>(mut attempt: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    attempt()
}

fn open_inner(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() || cm_platform::file_link_count(&file)? != 1 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe source disk",
        ));
    }
    #[cfg(windows)]
    cm_platform::check_owned_file(&file)?;
    Ok(file)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn prepared_output_rejects_replacement_resize_and_links() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("disk.img");
        let file = disk::create_sparse_disk(&path, 4 << 20).unwrap();
        assert!(verify_output(&file, &path, 4 << 20).is_ok());
        file.set_len(2 << 20).unwrap();
        assert!(verify_output(&file, &path, 4 << 20).is_err());
        file.set_len(4 << 20).unwrap();
        let original = directory.path().join("original.img");
        std::fs::rename(&path, &original).unwrap();
        let replacement = disk::create_sparse_disk(&path, 4 << 20).unwrap();
        assert!(verify_output(&file, &path, 4 << 20).is_err());
        drop(replacement);
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&original, &path).unwrap();
        assert!(verify_output(&file, &path, 4 << 20).is_err());
        std::fs::remove_file(&path).unwrap();
        std::fs::hard_link(&original, &path).unwrap();
        assert!(verify_output(&file, &path, 4 << 20).is_err());
    }
}
