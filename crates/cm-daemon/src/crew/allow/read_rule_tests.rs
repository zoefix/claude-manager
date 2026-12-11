use super::*;

struct Place {
    _dir: tempfile::TempDir,
    root: PathBuf,
    base: PathBuf,
}

fn place() -> Place {
    let dir = tempfile::tempdir().unwrap();
    let top = dir.path().canonicalize().unwrap();
    let root = top.join("data");
    let base = top.join("work");
    std::fs::create_dir_all(root.join("logs")).unwrap();
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(root.join("logs/run.log"), "ok\n").unwrap();
    std::fs::write(top.join("private.txt"), "secret\n").unwrap();
    Place {
        _dir: dir,
        root,
        base,
    }
}

fn covered(place: &Place, command: &str) -> bool {
    let command = command
        .replace("ROOT", &place.root.display().to_string())
        .replace("TOP", &place.root.parent().unwrap().display().to_string());
    covers(&place.root, &command, &place.base)
}

/// SRPTGR5E: reading the folder's files with programs that only read is covered.
#[test]
fn reading_the_folder_with_a_reader_is_covered() {
    let place = place();
    for command in [
        "cat ROOT/logs/run.log",
        "head -n 20 ROOT/logs/run.log",
        "tail -n5 ROOT/logs/run.log",
        "wc -l ROOT/logs/run.log ROOT/logs",
        "ls -la ROOT",
        "ls -R ROOT/logs",
        "du -sh ROOT",
        "grep -rn needle ROOT/logs",
        "grep -A 3 needle ROOT/logs/run.log",
        "rg -n needle ROOT",
        "shasum -a 256 ROOT/logs/run.log",
        "diff -u ROOT/logs/run.log ROOT/logs/new.log",
        "cat -- ROOT/logs/run.log",
        "cp ROOT/logs/run.log ./run.log",
        "cp -R ROOT/logs copied",
    ] {
        assert!(covered(&place, command), "{command}");
    }
}

/// SRPTGR5E: anything else is asked about.
#[test]
fn what_is_not_plainly_reading_the_folder_is_not_covered() {
    let place = place();
    for command in [
        "cat TOP/private.txt",
        "cat ROOT/../private.txt",
        "cat ROOT/logs/run.log TOP/private.txt",
        "cat logs/run.log",
        "cat",
        "cat -",
        "ls",
        "grep needle",
        "grep -R needle ROOT",
        "grep -e needle ROOT",
        "grep --include=x needle ROOT",
        "rg needle",
        "rg --pre sh needle ROOT",
        "ls -L ROOT",
        "head -5 ROOT/logs/run.log",
        "head -n x ROOT/logs/run.log",
        "diff -r ROOT/logs ROOT/other",
        "tail -f ROOT/logs/run.log",
        "cat ROOT/logs/*.log",
        "cat 'ROOT/logs/run.log'",
        "cat ROOT/logs/run.log; rm -rf ROOT",
        "cat ROOT/logs/run.log | sh",
        "cat ROOT/logs/run.log > ROOT/x",
        "rm ROOT/logs/run.log",
        "sed -i s/a/b/ ROOT/logs/run.log",
        "cp ROOT/logs/run.log ROOT/copy.log",
        "cp ROOT/logs/run.log TOP/elsewhere.log",
        "cp -L ROOT/logs here",
        "cp ROOT/logs/run.log",
        "cp TOP/private.txt ./private.txt",
    ] {
        assert!(!covered(&place, command), "{command}");
    }
}

/// SRPTGR5E: a link in the folder that leads out of it is not the folder's.
#[cfg(unix)]
#[test]
fn a_link_out_of_the_folder_is_not_covered() {
    let place = place();
    let top = place.root.parent().unwrap();
    std::os::unix::fs::symlink(top.join("private.txt"), place.root.join("leak.txt")).unwrap();
    std::os::unix::fs::symlink(top, place.root.join("up")).unwrap();
    for command in ["cat ROOT/leak.txt", "cat ROOT/up/private.txt", "ls ROOT/up"] {
        assert!(!covered(&place, command), "{command}");
    }
    // A folder that became a link is not the one the person confirmed.
    let moved = top.join("moved");
    std::fs::rename(&place.root, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &place.root).unwrap();
    assert!(!covered(&place, "cat ROOT/logs/run.log"));
}
