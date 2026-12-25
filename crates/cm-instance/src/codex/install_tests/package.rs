//! The official package in miniature, with enough noise in it for three pieces.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use sha2::{Digest, Sha256};

pub(super) const VERSION: &str = "0.180.0";
pub(super) const MACHINE: &str = "aarch64";
/// More than is in it, as the real one is told of too.
pub(super) const UNPACKED_BYTES: u64 = 20_000_000;

pub(super) static PACKAGE: LazyLock<Packed> = LazyLock::new(Packed::new);

pub(super) struct Packed {
    /// What is in it, sorted by name.
    pub files: Vec<(&'static str, Vec<u8>)>,
    pub bytes: Vec<u8>,
    pub sha256: String,
}

impl Packed {
    fn new() -> Self {
        let manifest = format!(
            r#"{{
  "layoutVersion": 1,
  "version": "{VERSION}",
  "target": "{MACHINE}-unknown-linux-musl",
  "variant": "codex",
  "entrypoint": "bin/codex",
  "execServer": "bin/codex-exec-server",
  "resourcesDir": "codex-resources",
  "pathDir": "codex-path"
}}
"#
        );
        let files = vec![
            ("bin/codex", program(&format!("echo {VERSION}\n"))),
            ("bin/codex-exec-server", program("exit 0\n")),
            ("codex-package.json", manifest.into_bytes()),
            ("codex-path/rg", noise(9_500_000)),
            ("codex-resources/bwrap", program("exit 0\n")),
        ];
        let folder = tempfile::tempdir().unwrap();
        for (name, content) in &files {
            place(&folder.path().join(name), content);
        }
        // A Mac's tar pads what it writes to a pipe, and its gzip takes that for damage.
        let packed = folder.path().join("package.tar.gz");
        let mut tar = Command::new("tar");
        tar.arg("-czf")
            .arg(&packed)
            .arg("-C")
            .arg(folder.path())
            .args(["bin", "codex-package.json", "codex-path", "codex-resources"])
            // A Mac would put in files of its own about these.
            .env("COPYFILE_DISABLE", "1");
        let output = cm_platform::std_child_output(&mut tar).unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{said}");
        let bytes = fs::read(&packed).unwrap();
        let digest = Sha256::digest(&bytes);
        Self {
            files,
            sha256: digest.iter().map(|byte| format!("{byte:02x}")).collect(),
            bytes,
        }
    }
}

pub(super) fn package_name(machine: &str, kind: &str) -> String {
    format!("codex-package-{machine}-unknown-linux-musl.{kind}")
}

pub(super) fn program(body: &str) -> Vec<u8> {
    format!("#!/bin/sh\n{body}").into_bytes()
}

/// Writes a file that may be run, and the folders it is in.
pub(super) fn place(path: &Path, content: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
    fs::set_permissions(path, Permissions::from_mode(0o755)).unwrap();
}

/// Bytes that take as much room packed as they do now.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut bytes = Vec::with_capacity(length + 8);
    while bytes.len() < length {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes.extend_from_slice(&state.to_le_bytes());
    }
    bytes.truncate(length);
    bytes
}
