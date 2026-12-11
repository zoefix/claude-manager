//! The project's script a command runs, read as it is when the member asks: its SHA-256, and its
//! text for the approval card. It is read like a watched file: inside the goal's folders, without
//! `..` and without following a link, so what is read is what the command names.

use std::io::Read;
use std::path::{Path, PathBuf};

use cm_proto::MAX_CREW_SCRIPT_BYTES;
use sha2::{Digest, Sha256};

use crate::crew::waits::paths::{self, Looked};

/// Longest script read for its fingerprint; a longer one is asked about every time.
const MAX_HASHED_BYTES: u64 = 32 * 1024 * 1024;

/// A script as it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::crew) struct Seen {
    /// As the command names it, from the task's folder.
    pub(in crate::crew) path: String,
    pub(in crate::crew) sha256: String,
    pub(in crate::crew) bytes: u64,
    /// Its text, when it is text and the card shows it whole.
    pub(in crate::crew) text: Option<String>,
}

/// Reads `named`, the file a command runs, from `base` inside `roots`. Blocking.
pub(super) fn read(named: &str, base: &Path, roots: &[PathBuf]) -> Option<Seen> {
    let path = paths::absolute(named, base).ok()?;
    let Looked::File(file) = paths::look(&path, roots) else {
        return None;
    };
    let mut hasher = Sha256::new();
    let mut kept: Vec<u8> = Vec::new();
    let mut bytes: u64 = 0;
    let mut reader = file.take(MAX_HASHED_BYTES + 1);
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = reader.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        let chunk = buffer.get(..read)?;
        hasher.update(chunk);
        if kept.len() <= MAX_CREW_SCRIPT_BYTES {
            kept.extend_from_slice(chunk);
        }
        bytes = bytes.saturating_add(u64::try_from(read).ok()?);
    }
    if bytes > MAX_HASHED_BYTES {
        return None;
    }
    let text = (kept.len() <= MAX_CREW_SCRIPT_BYTES && !kept.contains(&0))
        .then(|| String::from_utf8(kept).ok())
        .flatten();
    Some(Seen {
        path: shown(&path, base),
        sha256: hex(&hasher.finalize()),
        bytes,
        text,
    })
}

/// The path as the member reads it: from its folder when it is there, else whole.
fn shown(path: &Path, base: &Path) -> String {
    path.strip_prefix(base)
        .ok()
        .filter(|rest| !rest.as_os_str().is_empty())
        .unwrap_or(path)
        .display()
        .to_string()
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        (dir, root)
    }

    /// SRPTGR5E.
    #[test]
    fn a_script_is_read_with_its_fingerprint_and_text() {
        let (_dir, root) = folder();
        std::fs::write(root.join("scripts/check.sh"), "echo ok\n").unwrap();
        let roots = [root.clone()];
        let seen = read("./scripts/check.sh", &root, &roots).unwrap();
        assert_eq!(
            seen,
            Seen {
                path: "scripts/check.sh".into(),
                sha256: "4726de74e6ad02ddb5decee701960c06c6fd91a871f95238350941eed7dbb22a".into(),
                bytes: 8,
                text: Some("echo ok\n".into()),
            }
        );
        let whole = root.join("scripts/check.sh").display().to_string();
        assert_eq!(
            read(&whole, Path::new("/elsewhere"), &roots).unwrap().path,
            whole
        );

        std::fs::write(root.join("scripts/check.sh"), "echo changed\n").unwrap();
        assert_ne!(
            read("scripts/check.sh", &root, &roots).unwrap().sha256,
            seen.sha256
        );
    }

    /// SRPTGR5E: what is not text, or longer than the card shows, still has its fingerprint.
    #[test]
    fn a_script_that_is_not_text_has_no_text() {
        let (_dir, root) = folder();
        let roots = [root.clone()];
        std::fs::write(root.join("tool"), [0x7f, b'E', b'L', b'F', 0, 1]).unwrap();
        let binary = read("./tool", &root, &roots).unwrap();
        assert_eq!((binary.bytes, binary.text), (6, None));
        std::fs::write(root.join("long.sh"), "#".repeat(MAX_CREW_SCRIPT_BYTES + 1)).unwrap();
        let long = read("long.sh", &root, &roots).unwrap();
        assert_eq!(long.text, None);
        assert_eq!(long.bytes, MAX_CREW_SCRIPT_BYTES as u64 + 1);
    }

    /// SRPTGR5E: nothing outside the goal's folders, nothing through a link, nothing above.
    #[cfg(unix)]
    #[test]
    fn a_script_is_read_only_inside_the_folders_without_links() {
        let (_dir, root) = folder();
        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().canonicalize().unwrap().join("secret.sh");
        std::fs::write(&secret, "echo secret\n").unwrap();
        std::os::unix::fs::symlink(&secret, root.join("link.sh")).unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("away")).unwrap();
        let roots = [root.clone()];
        for named in [
            "link.sh",
            "away/secret.sh",
            "../secret.sh",
            "scripts/../link.sh",
            "missing.sh",
            "scripts",
            secret.to_str().unwrap(),
        ] {
            assert_eq!(read(named, &root, &roots), None, "{named}");
        }
    }
}
