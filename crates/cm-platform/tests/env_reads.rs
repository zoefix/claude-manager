//! Every `CM_*` variable is read through `cm_platform::env_override`, which keeps the installed
//! app from following settings that change what it trusts. This scans the crates' sources for
//! reads that bypass it.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};

/// Calls that read one environment variable by name.
const READERS: [&str; 5] = [
    "var_os",
    "env::var",
    "try_from_env",
    "with_env_var",
    "getenv",
];

/// Reads allowed to bypass the gate, with the reason.
const ALLOWED: [(&str, &str); 2] = [
    (
        "cm-daemon/src/account_archive/speed_tests.rs",
        "an ignored benchmark run by hand; test code, never in the app",
    ),
    (
        "cm-daemon/src/voice/live_tests.rs",
        "ignored real-service checks run by hand with the person's keys; test code, never in the app",
    ),
];

#[test]
fn no_cm_variable_is_read_around_the_gate() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut sources = Vec::new();
    for entry in fs::read_dir(&crates).unwrap() {
        let source = entry.unwrap().path().join("src");
        if source.is_dir() {
            collect_rust_files(&source, &mut sources);
        }
    }
    assert!(sources.len() > 100, "found only {} files", sources.len());
    let mut bypasses = Vec::new();
    for file in sources {
        let relative = file
            .strip_prefix(&crates)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if ALLOWED.iter().any(|(allowed, _)| relative == *allowed) {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap();
        if reads_cm_variable(&text) {
            bypasses.push(relative);
        }
    }
    assert!(
        bypasses.is_empty(),
        "read CM_* through cm_platform::env_override instead: {bypasses:?}"
    );
}

#[test]
fn the_scan_sees_reads_spread_over_lines() {
    assert!(reads_cm_variable("std::env::var_os(\"CM_HOME\")"));
    assert!(reads_cm_variable("std::env::var(\n    \"CM_RUNTIME\",\n)"));
    assert!(reads_cm_variable("EnvFilter::try_from_env( \"CM_LOG\" )"));
    assert!(!reads_cm_variable("std::env::var_os(\"HOME\")"));
    assert!(!reads_cm_variable(
        "const NAME: &str = \"CM_SANDBOX_CHILD_PID=\";"
    ));
}

fn reads_cm_variable(text: &str) -> bool {
    READERS.iter().any(|reader| {
        text.match_indices(reader).any(|(at, _)| {
            let rest = text[at + reader.len()..].trim_start();
            rest.strip_prefix('(')
                .is_some_and(|arguments| arguments.trim_start().starts_with("\"CM_"))
        })
    })
}

fn collect_rust_files(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}
