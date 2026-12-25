//! Runs the tests of the program that copies an account's disk, against made-up file systems.
#![cfg(unix)]

use std::path::Path;
use std::process::Command;

fn passes(test: &str) {
    let python = cm_platform::std_child_output(Command::new("python3").args([
        "-I",
        "-c",
        "import sys; print(sys.version_info >= (3, 9))",
    ]));
    if !python.is_ok_and(|result| result.stdout.starts_with(b"True")) {
        eprintln!("skipped: no Python 3.9 or later");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .args(["-I", "-B"])
            .arg(root.join("tests").join(test)),
    )
    .expect("disk copier test subprocess");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_copier_keeps_its_contract() {
    passes("archive_copy_test.py");
}

#[test]
fn a_copy_has_no_codex_sign_in_and_no_codex_conversations() {
    passes("python/archive_copy_codex_test.py");
}
