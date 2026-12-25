use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::iter;
use std::path::Path;
#[cfg(windows)]
use std::time::Duration;

use age::{DecryptError, Decryptor, Encryptor};
use cm_model::BackupPassword;
use sha2::Digest;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use cm_proto::ArchiveStage;

use super::error::{ArchiveError, Context, Result, Role, require, unchanged};
use super::files::{self, Source};
use super::format::{BLOCK, Entry, MAGIC, MAX_MANIFEST, MAX_STORED, Manifest};
use super::leftovers::Note;
use super::pipeline::{self, Block};
use super::progress::Progress;

/// How long to keep trying to put the finished file in place while a virus scanner holds it.
#[cfg(windows)]
const PUBLISH_LIMIT: Duration = Duration::from_secs(120);
/// Room left over on the destination besides the file itself.
const SPACE_MARGIN: u64 = 16 << 20;
/// The age stream adds this much to each 64 KiB chunk.
const CHUNK: u64 = 64 << 10;
const TAG: u64 = 16;
/// The age header for one password recipient, with room to spare.
const HEADER: u64 = 1024;

#[cfg(test)]
pub(super) fn write(
    root: &Path,
    target: &Path,
    manifest: &Manifest,
    password: &BackupPassword,
    overwrite: bool,
    work_factor: u8,
    token: &CancellationToken,
) -> Result<()> {
    let data = tempfile::tempdir()?;
    write_with_progress(
        &root.into(),
        target,
        manifest,
        password,
        overwrite,
        work_factor,
        token,
        &Progress::silent(),
        &super::leftovers::staging(data.path()),
    )
}

/// The size of the finished file for this manifest.
fn encrypted_size(manifest_bytes: usize, stored: u64) -> u64 {
    let plaintext = (MAGIC.len() as u64 + 4 + manifest_bytes as u64).saturating_add(stored);
    let chunks = plaintext.div_ceil(CHUNK).max(1);
    HEADER + TAG + plaintext + chunks * TAG
}

/// Refuses before writing when the destination cannot hold the whole file.
fn ensure_room(parent: &Path, needed: u64) -> Result<()> {
    let Ok(volume) = cm_platform::volume_info(parent) else {
        return Ok(());
    };
    if volume.available_bytes < needed {
        return Err(ArchiveError::NoSpace {
            role: Role::Destination,
            needed,
            available: volume.available_bytes,
        });
    }
    Ok(())
}

/// `notes` is where exports say what they make outside the data folder (`leftovers`).
#[allow(clippy::too_many_arguments)]
pub(super) fn write_with_progress(
    source: &Source,
    target: &Path,
    manifest: &Manifest,
    password: &BackupPassword,
    overwrite: bool,
    work_factor: u8,
    token: &CancellationToken,
    progress: &Progress,
    notes: &Path,
) -> Result<()> {
    let parent = target
        .parent()
        .ok_or(ArchiveError::Invalid("missing output directory"))?;
    let name = target
        .file_name()
        .ok_or(ArchiveError::Invalid("missing output filename"))?;
    let canonical_target = fs::canonicalize(parent).role(Role::Destination)?.join(name);
    if canonical_target.starts_with(fs::canonicalize(source.root()).role(Role::AccountFiles)?) {
        return Err(ArchiveError::AmongDisks);
    }
    manifest.validate()?;
    for entry in &manifest.entries {
        if manifest.schema >= 2 && entry.path == files::DISK {
            require(
                entry.source.as_ref().is_some_and(|source| {
                    source.override_path.is_some() && source.original_disk.is_some()
                }),
                "Linux disk history exclusion is required",
            )?;
        }
    }
    let json = Zeroizing::new(serde_json::to_vec(manifest)?);
    require(json.len() <= MAX_MANIFEST, "manifest exceeds size limit")?;
    let stored = manifest.stored_bytes();
    ensure_room(parent, encrypted_size(json.len(), stored) + SPACE_MARGIN)?;
    // Outlives the file, which has the name the person chose only once it is finished.
    let note = Note::of_file(notes, parent).role(Role::Workspace)?;
    let mut temporary = note.create_file().role(Role::Destination)?;
    #[cfg(windows)]
    {
        cm_platform::protect_private_file(temporary.path(), temporary.as_file())
            .role(Role::Destination)?;
        cm_platform::check_private_file(temporary.as_file()).role(Role::Destination)?;
    }
    files::mode(temporary.as_file(), false).role(Role::Destination)?;
    let mut recipient = age::scrypt::Recipient::new(password.secret().clone());
    recipient.set_work_factor(work_factor.clamp(1, 20));
    let encryptor = Encryptor::with_recipients(iter::once(&recipient as &dyn age::Recipient))
        .map_err(ArchiveError::Encrypt)?;
    progress.stage(ArchiveStage::Writing, stored);
    pipeline::write_behind(temporary.as_file_mut(), |chunks| {
        let mut writer = encryptor.wrap_output(chunks)?;
        encode(source, manifest, &json, &mut writer, token, progress)?;
        writer.finish()?;
        Ok(())
    })?;
    files::cancelled(token)?;
    let originals: Vec<_> = manifest
        .entries
        .iter()
        .filter_map(|entry| entry.source.as_ref()?.original_disk.as_ref())
        .collect();
    progress.stage(
        ArchiveStage::Verifying,
        originals.iter().map(|original| original.stored).sum(),
    );
    // The original disk is read once more while the system writes the file out.
    std::thread::scope(|scope| {
        let checked = scope.spawn(|| -> Result<()> {
            for original in &originals {
                files::verify_disk(original, token, progress)?;
            }
            Ok(())
        });
        let synced = temporary.as_file().sync_all().role(Role::Destination);
        let checked = checked
            .join()
            .unwrap_or_else(|_| Err(ArchiveError::Invalid("archive check panicked")));
        checked.and(synced)
    })?;
    files::cancelled(token)?;
    if overwrite {
        match fs::symlink_metadata(target) {
            Ok(_) => {
                files::open(target).role(Role::Destination)?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).role(Role::Destination),
        }
    }
    publish(temporary, target, overwrite)?;
    files::sync_directory(parent).role(Role::Destination)
}

/// Puts the finished file in place.
fn persist(
    temporary: tempfile::NamedTempFile,
    target: &Path,
    overwrite: bool,
) -> std::result::Result<(), tempfile::PersistError> {
    if overwrite {
        temporary.persist(target).map(drop)
    } else {
        temporary.persist_noclobber(target).map(drop)
    }
}

fn publish_error(error: std::io::Error, overwrite: bool) -> ArchiveError {
    if !overwrite && error.kind() == std::io::ErrorKind::AlreadyExists {
        ArchiveError::Exists
    } else {
        ArchiveError::File {
            role: Role::Destination,
            source: error,
        }
    }
}

#[cfg(not(windows))]
fn publish(temporary: tempfile::NamedTempFile, target: &Path, overwrite: bool) -> Result<()> {
    persist(temporary, target, overwrite).map_err(|error| publish_error(error.error, overwrite))
}

/// On Windows, a scanner that just opened the finished file is waited for.
#[cfg(windows)]
fn publish(temporary: tempfile::NamedTempFile, target: &Path, overwrite: bool) -> Result<()> {
    let started = std::time::Instant::now();
    let mut temporary = temporary;
    loop {
        match persist(temporary, target, overwrite) {
            Ok(()) => return Ok(()),
            Err(error)
                if publish_may_succeed_later(&error.error) && started.elapsed() < PUBLISH_LIMIT =>
            {
                temporary = error.file;
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(error) => return Err(publish_error(error.error, overwrite)),
        }
    }
}

/// A security scanner reading a file just written refuses to let it be renamed meanwhile.
#[cfg(windows)]
fn publish_may_succeed_later(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(5 | 32 | 33))
}

fn role_of(entry: &Entry) -> Role {
    if entry.path == files::DISK {
        Role::LinuxDisk
    } else {
        Role::AccountFiles
    }
}

fn encode(
    source: &Source,
    manifest: &Manifest,
    json: &[u8],
    writer: &mut impl Write,
    token: &CancellationToken,
    progress: &Progress,
) -> Result<()> {
    writer.write_all(MAGIC)?;
    writer.write_all(&(json.len() as u32).to_be_bytes())?;
    writer.write_all(json)?;
    let entries: Vec<&Entry> = manifest
        .entries
        .iter()
        .filter(|entry| !entry.directory)
        .collect();
    pipeline::read_ahead(
        |feeder| {
            for entry in &entries {
                if !read_entry(source, entry, token, feeder).role(role_of(entry))? {
                    break;
                }
            }
            Ok(())
        },
        |drain| {
            while let Some(Block { buffer, length, .. }) = drain.next()? {
                writer.write_all(&buffer[..length])?;
                progress.advance(length as u64);
                drain.recycle(buffer);
            }
            Ok(())
        },
    )
}

/// Reads and hashes one file's extents for the writer; `false` once the writer stopped.
fn read_entry(
    source: &Source,
    entry: &Entry,
    token: &CancellationToken,
    feeder: &mut pipeline::Feeder,
) -> Result<bool> {
    files::cancelled(token)?;
    let scanned = entry
        .source
        .as_ref()
        .ok_or(ArchiveError::Invalid("missing source snapshot"))?;
    let path = scanned
        .override_path
        .clone()
        .unwrap_or_else(|| source.file(&entry.path));
    let mut file = files::open(&path)?;
    let identity = files::identity(&file)?;
    let modified = file.metadata()?.modified()?;
    unchanged(
        scanned.identity == identity && scanned.modified == modified,
        "source changed since scan",
    )?;
    unchanged(file.metadata()?.len() == entry.size, "source size changed")?;
    let mut hash = files::digest(entry.size);
    for extent in &entry.extents {
        files::cancelled(token)?;
        let Some(mut buffer) = feeder.buffer() else {
            return Ok(false);
        };
        let length = extent.length as usize;
        file.seek(SeekFrom::Start(extent.offset))?;
        file.read_exact(&mut buffer[..length])?;
        files::add_extent(&mut hash, extent, &buffer[..length]);
        if !feeder.send(Block {
            buffer,
            offset: extent.offset,
            length,
        }) {
            return Ok(false);
        }
    }
    unchanged(
        files::hex(&hash.finalize()) == entry.content_hash
            && files::identity(&file)? == identity
            && file.metadata()?.len() == entry.size
            && file.metadata()?.modified()? == modified,
        "source changed during export",
    )?;
    Ok(true)
}

#[cfg(test)]
pub(super) fn read(
    path: &Path,
    password: &BackupPassword,
    destination: Option<&Path>,
    token: &CancellationToken,
) -> Result<Manifest> {
    read_with_progress(path, password, destination, token, &Progress::silent())
}

/// Counts the encrypted bytes read for the operation's progress.
struct Counted<'a, R> {
    inner: R,
    progress: &'a Progress,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buffer)?;
        self.progress.advance(read as u64);
        Ok(read)
    }
}

/// Authenticates the file and, with a `destination`, extracts it there. `progress` counts
/// the file's bytes in its current stage.
#[cfg(test)]
pub(super) fn read_with_progress(
    path: &Path,
    password: &BackupPassword,
    destination: Option<&Path>,
    token: &CancellationToken,
    progress: &Progress,
) -> Result<Manifest> {
    read_accepting(path, password, destination, token, progress, &|_| Ok(()))
}

/// Authenticates the file and, with a `destination`, extracts it there. `progress` counts
/// the file's bytes in its current stage. `accept` sees the manifest as soon as it is
/// decrypted and checked, and can refuse the copy before anything else is read or extracted.
pub(super) fn read_accepting(
    path: &Path,
    password: &BackupPassword,
    destination: Option<&Path>,
    token: &CancellationToken,
    progress: &Progress,
    accept: &dyn Fn(&Manifest) -> Result<()>,
) -> Result<Manifest> {
    let file = files::open(path).role(Role::Archive)?;
    let size = file.metadata().role(Role::Archive)?.len();
    require(
        size <= MAX_STORED + MAX_STORED / 2048 + MAX_MANIFEST as u64 + 8192,
        "encrypted archive too large",
    )?;
    progress.total(size);
    let file = Counted {
        inner: file,
        progress,
    };
    let decryptor = Decryptor::new(file).map_err(classify)?;
    require(
        decryptor.is_scrypt(),
        "archive must use password encryption",
    )?;
    let mut identity = age::scrypt::Identity::new(password.secret().clone());
    identity.set_max_work_factor(20);
    let mut reader = decryptor
        .decrypt(iter::once(&identity as &dyn age::Identity))
        .map_err(classify)?;
    decode(&mut reader, destination, token, accept)
}

fn classify(error: DecryptError) -> ArchiveError {
    match error {
        DecryptError::DecryptionFailed => ArchiveError::Password,
        other => ArchiveError::Decrypt(other),
    }
}

fn decode(
    reader: &mut impl Read,
    destination: Option<&Path>,
    token: &CancellationToken,
    accept: &dyn Fn(&Manifest) -> Result<()>,
) -> Result<Manifest> {
    let mut magic = [0; 8];
    reader
        .read_exact(&mut magic)
        .map_err(ArchiveError::Contents)?;
    require(&magic == MAGIC, "invalid archive magic")?;
    let mut length = [0; 4];
    reader
        .read_exact(&mut length)
        .map_err(ArchiveError::Contents)?;
    let length = u32::from_be_bytes(length) as usize;
    require(
        length > 0 && length <= MAX_MANIFEST,
        "manifest exceeds size limit",
    )?;
    let mut json = Zeroizing::new(vec![0; length]);
    reader
        .read_exact(&mut json)
        .map_err(ArchiveError::Contents)?;
    let manifest: Manifest = serde_json::from_slice(&json)?;
    manifest.validate()?;
    accept(&manifest)?;
    if let Some(root) = destination {
        files::directory(root).role(Role::Workspace)?;
    }
    let mut directories: Vec<_> = manifest
        .entries
        .iter()
        .filter(|entry| {
            entry.directory && entry.path != "browser" && !entry.path.starts_with("browser/")
        })
        .collect();
    directories.sort_by_key(|entry| entry.path.len());
    for entry in &directories {
        if let Some(root) = destination {
            files::make_directory(&root.join(&entry.path)).role(Role::Workspace)?;
        }
    }
    let mut bytes = Zeroizing::new(vec![0; BLOCK]);
    for entry in manifest.entries.iter().filter(|entry| !entry.directory) {
        files::cancelled(token)?;
        let mut output = destination
            .filter(|_| !entry.path.starts_with("browser/"))
            .map(|root| files::fresh(&root.join(&entry.path), entry.executable))
            .transpose()
            .role(Role::Workspace)?;
        if let Some(file) = &output {
            files::prepare_sparse(file).role(Role::Workspace)?;
            file.set_len(entry.size).role(Role::Workspace)?;
        }
        let mut hash = files::digest(entry.size);
        for extent in &entry.extents {
            files::cancelled(token)?;
            let block = &mut bytes[..extent.length as usize];
            reader.read_exact(block).map_err(ArchiveError::Contents)?;
            require(!pipeline::is_zero(block), "noncanonical zero extent")?;
            files::add_extent(&mut hash, extent, block);
            if let Some(file) = &mut output {
                file.seek(SeekFrom::Start(extent.offset))
                    .role(Role::Workspace)?;
                file.write_all(block).role(Role::Workspace)?;
            }
        }
        require(
            files::hex(&hash.finalize()) == entry.content_hash,
            "file hash mismatch",
        )?;
        if let Some(file) = output {
            file.sync_all().role(Role::Workspace)?;
        }
    }
    let mut trailing = [0];
    require(
        reader.read(&mut trailing).map_err(ArchiveError::Contents)? == 0,
        "trailing archive contents",
    )?;
    if let Some(root) = destination {
        for entry in directories.iter().rev() {
            files::sync_directory(&root.join(&entry.path)).role(Role::Workspace)?;
        }
        files::sync_directory(root).role(Role::Workspace)?;
    }
    Ok(manifest)
}
