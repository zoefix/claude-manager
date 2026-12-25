//! The parser against the real `/usr/bin/git` on generated files: both must accept the same
//! files and see the same names and values. Needs the Command Line Tools' git.

use std::path::Path;
use std::process::Command;

use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};

use super::parse::parse;
use super::tests::config_text;

const GIT: &str = "/usr/bin/git";

type Pairs = Vec<(Vec<u8>, Option<Vec<u8>>)>;

/// What `git config --list -z` reports, or `None` when git refuses the file.
fn git_reads(file: &Path, home: &Path) -> Option<Pairs> {
    let mut command = Command::new(GIT);
    command
        .args(["config", "--file"])
        .arg(file)
        .args(["--list", "-z"])
        .env_clear()
        .env("HOME", home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("PATH", "/usr/bin:/bin");
    let output = cm_platform::std_child_output(&mut command).expect("git runs");
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("bad config"),
            "unexpected git failure: {stderr}"
        );
        return None;
    }
    Some(
        output
            .stdout
            .split(|&byte| byte == 0)
            .filter(|record| !record.is_empty())
            .map(
                |record| match record.iter().position(|&byte| byte == b'\n') {
                    Some(newline) => (
                        record[..newline].to_vec(),
                        Some(record[newline + 1..].to_vec()),
                    ),
                    None => (record.to_vec(), None),
                },
            )
            .collect(),
    )
}

/// Before 2.45, git made a space of every blank inside a value.
fn keeps_blanks(file: &Path, home: &Path) -> bool {
    std::fs::write(file, b"[a]a=-\t-").unwrap();
    git_reads(file, home) == Some(vec![(b"a.a".to_vec(), Some(b"-\t-".to_vec()))])
}

fn with_spaces(pairs: Pairs) -> Pairs {
    let spaced = |byte: u8| match byte {
        b'\t' | b'\r' => b' ',
        byte => byte,
    };
    let of = |value: Vec<u8>| value.into_iter().map(spaced).collect();
    pairs
        .into_iter()
        .map(|(name, value)| (name, value.map(of)))
        .collect()
}

#[test]
fn agrees_with_git_on_generated_files() {
    if !Path::new(GIT).exists() {
        eprintln!("skipped: {GIT} is missing");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config");
    let mut runner = TestRunner::new(Config {
        cases: 400,
        ..Config::default()
    });
    let accepted = std::cell::Cell::new(0);
    let is_exact = keeps_blanks(&file, dir.path());
    runner
        .run(&config_text(), |source| {
            std::fs::write(&file, &source).unwrap();
            let mut ours = parse(&source).ok().map(|entries| {
                entries
                    .into_iter()
                    .map(|entry| (entry.name, entry.value))
                    .collect::<Pairs>()
            });
            let mut theirs = git_reads(&file, dir.path());
            if theirs.is_some() {
                accepted.set(accepted.get() + 1);
            }
            if !is_exact {
                (ours, theirs) = (ours.map(with_spaces), theirs.map(with_spaces));
            }
            prop_assert_eq!(ours, theirs, "file: {:?}", String::from_utf8_lossy(&source));
            Ok(())
        })
        .unwrap();
    // The generated files must exercise both outcomes.
    assert!(
        (100..=380).contains(&accepted.get()),
        "{} accepted",
        accepted.get()
    );
}
