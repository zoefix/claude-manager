//! The scripts with real `sh` and git, as Linux runs them (the commands they use are POSIX,
//! so the Mac's run alike): a worktree set aside keeps nothing but its `.git`, git removes it
//! and forgets it, and one put back has everything again, or keeps what could not go back.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use super::*;

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = cm_platform::std_child_output(
        Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null"),
    )
    .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn script(script: &str, args: &[&str]) -> Output {
    cm_platform::std_child_output(Command::new("sh").args(["-c", script, "sh"]).args(args)).unwrap()
}

fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A repository with a worktree of hidden files, a folder and a link in it.
fn worktree() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("src/a.rs"), "a\n").unwrap();
    std::fs::write(repo.join(".hidden"), "h\n").unwrap();
    std::fs::write(repo.join("..dots"), "d\n").unwrap();
    git(&repo, &["add", "."]);
    git(
        &repo,
        &[
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "user.name=t",
            "commit",
            "-qm",
            "start",
        ],
    );
    let worktree = repo.join(".claude/worktrees/cm-lucky-t0001");
    git(
        &repo,
        &[
            "-c",
            "checkout.workers=8",
            "worktree",
            "add",
            "-q",
            "-b",
            "cm/lucky/t0001",
            worktree.to_str().unwrap(),
        ],
    );
    std::os::unix::fs::symlink("/etc", worktree.join("link")).unwrap();
    (dir, repo, worktree)
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_worktree_set_aside_is_removed_and_forgotten_by_git() {
    let (_dir, repo, worktree) = worktree();
    let aside = repo.join(".claude/worktrees/.cm-task-aside.cm-lucky-t0001.0a1b2c");
    let (place, aside_text) = (worktree.to_str().unwrap(), aside.to_str().unwrap());
    assert!(script(SET_ASIDE, &[place, aside_text]).status.success());
    assert_eq!(names(&worktree), [".git"]);
    assert_eq!(names(&aside), ["..dots", ".hidden", "link", "src"]);
    assert_eq!(
        text(&script(LEFT_IN, &[place])),
        "",
        "nothing but .git is left"
    );
    let tree = format!("--work-tree={aside_text}");
    assert_eq!(
        git(
            &worktree,
            &["--no-optional-locks", &tree, "status", "--porcelain"]
        ),
        "?? link\n",
        "git looks at the files where they are now"
    );
    git(&repo, &["worktree", "remove", "--force", place]);
    assert!(!worktree.exists());
    assert!(!git(&repo, &["worktree", "list", "--porcelain"]).contains("cm-lucky-t0001"));

    assert!(script(CLEAR_AWAY, &[aside_text]).status.success());
    for _ in 0..200 {
        if !aside.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!aside.exists(), "deleted by a process of its own");
    assert!(
        Path::new("/etc").exists(),
        "a link is deleted, not followed"
    );
}

#[test]
fn what_is_written_in_the_worktree_after_it_was_set_aside_is_seen() {
    let (_dir, repo, worktree) = worktree();
    let aside = repo.join(".claude/worktrees/.cm-task-aside.cm-lucky-t0001.0a1b2f");
    let place = worktree.to_str().unwrap();
    assert!(
        script(SET_ASIDE, &[place, aside.to_str().unwrap()])
            .status
            .success()
    );
    std::fs::write(worktree.join("late.txt"), "new\n").unwrap();
    std::fs::write(worktree.join(".late"), "new\n").unwrap();
    let mut left: Vec<String> = text(&script(LEFT_IN, &[place]))
        .lines()
        .map(str::to_owned)
        .collect();
    left.sort();
    assert_eq!(left, [".late", "late.txt"]);
}

#[test]
fn a_worktree_with_nothing_but_git_is_not_set_aside() {
    let (_dir, repo, worktree) = worktree();
    let empty = repo.join(".claude/worktrees/cm-lucky-t0002");
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::write(empty.join(".git"), "gitdir: x\n").unwrap();
    let aside = repo.join(".claude/worktrees/.cm-task-aside.cm-lucky-t0002.0a1b2d");
    let out = script(
        SET_ASIDE,
        &[empty.to_str().unwrap(), aside.to_str().unwrap()],
    );
    assert!(!out.status.success());
    assert!(!aside.exists(), "no empty folder is left");
    let link = repo.join(".claude/worktrees/elsewhere");
    std::os::unix::fs::symlink(&worktree, &link).unwrap();
    let out = script(
        SET_ASIDE,
        &[link.to_str().unwrap(), aside.to_str().unwrap()],
    );
    assert!(
        !out.status.success(),
        "a link to a worktree is not followed"
    );
    assert!(names(&worktree).contains(&"src".to_owned()));
}

#[test]
fn files_put_back_are_all_there_again_or_kept_where_nothing_deletes_them() {
    let (_dir, repo, worktree) = worktree();
    let aside = repo.join(".claude/worktrees/.cm-task-aside.cm-lucky-t0001.0a1b2e");
    let kept = repo.join(".claude/worktrees/.cm-task-kept.cm-lucky-t0001.0a1b2e");
    let (place, aside_text, kept_text) = (
        worktree.to_str().unwrap(),
        aside.to_str().unwrap(),
        kept.to_str().unwrap(),
    );
    let before = names(&worktree);
    assert!(script(SET_ASIDE, &[place, aside_text]).status.success());
    let back = script(PUT_BACK, &[aside_text, place, kept_text]);
    assert_eq!(back.status.code(), Some(0));
    assert_eq!(names(&worktree), before);
    assert!(!aside.exists());
    assert_eq!(git(&worktree, &["status", "--porcelain"]), "?? link\n");
    assert_eq!(
        script(PUT_BACK, &[aside_text, place, kept_text])
            .status
            .code(),
        Some(0),
        "nothing set aside: nothing to do"
    );

    // Something new took a name meanwhile: neither is lost.
    assert!(script(SET_ASIDE, &[place, aside_text]).status.success());
    std::fs::write(worktree.join(".hidden"), "new\n").unwrap();
    let back = script(PUT_BACK, &[aside_text, place, kept_text]);
    assert_eq!(back.status.code(), Some(1));
    assert_eq!(
        std::fs::read_to_string(worktree.join(".hidden")).unwrap(),
        "new\n"
    );
    assert_eq!(names(&kept), [".hidden"]);
    assert!(worktree.join("src/a.rs").exists());
}

fn mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..800 {
        if done() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{what}");
}

/// GQQ0YZN0: on Windows a program holding a file can keep a folder from being renamed.
#[test]
fn a_folder_that_keeps_its_name_is_marked_and_never_put_back() {
    let (_dir, repo, worktree) = worktree();
    let folder = repo.join(".claude/worktrees");
    let aside = folder.join(".cm-task-aside.cm-lucky-t0001.0a1b2c");
    let kept = folder.join(".cm-task-kept.cm-lucky-t0001.0a1b2c");
    let (place, aside_text) = (worktree.to_str().unwrap(), aside.to_str().unwrap());
    assert!(script(SET_ASIDE, &[place, aside_text]).status.success());
    // The name it would take is taken.
    let taken = folder.join(".cm-task-gone.cm-lucky-t0001.0a1b2c");
    std::fs::create_dir(&taken).unwrap();
    std::fs::write(taken.join("theirs"), "t\n").unwrap();
    // And not all of it can be deleted yet.
    std::fs::create_dir(aside.join("held")).unwrap();
    std::fs::write(aside.join("held/open"), "o\n").unwrap();
    mode(&aside.join("held"), 0o500);

    let cleared = script(CLEAR_AWAY, &[aside_text]);
    assert_eq!(cleared.status.code(), Some(0), "{cleared:?}");
    until("what can go goes", || {
        names(&aside) == [".cm-task-gone.0a1b2c", "held"]
    });
    let back = script(PUT_BACK, &[aside_text, place, kept.to_str().unwrap()]);
    assert_eq!(back.status.code(), Some(0));
    assert_eq!(names(&worktree), [".git"], "nothing went back");
    assert!(!kept.exists());

    mode(&aside.join("held"), 0o700);
    until("the rest goes once it can, the mark last", || {
        !aside.exists()
    });
    assert!(taken.join("theirs").exists());
}

/// GQQ0YZN0.
#[test]
fn a_folder_that_cannot_be_marked_is_left_as_it_is() {
    let (_dir, repo, worktree) = worktree();
    let folder = repo.join(".claude/worktrees");
    let aside = folder.join(".cm-task-aside.cm-lucky-t0001.0a1b2c");
    let aside_text = aside.to_str().unwrap();
    assert!(
        script(SET_ASIDE, &[worktree.to_str().unwrap(), aside_text])
            .status
            .success()
    );
    std::fs::create_dir(folder.join(".cm-task-gone.cm-lucky-t0001.0a1b2c")).unwrap();
    mode(&aside, 0o500);

    let cleared = script(CLEAR_AWAY, &[aside_text]);
    mode(&aside, 0o700);
    assert_eq!(cleared.status.code(), Some(1), "{cleared:?}");
    assert_eq!(names(&aside), ["..dots", ".hidden", "link", "src"]);
}

/// An emptied folder that cannot be removed yet is no file of the worktree's to keep.
#[test]
fn files_all_put_back_leave_nothing_kept() {
    let (_dir, repo, worktree) = worktree();
    let folder = repo.join(".claude/worktrees");
    let aside = folder.join(".cm-task-aside.cm-lucky-t0001.0a1b2c");
    let kept = folder.join(".cm-task-kept.cm-lucky-t0001.0a1b2c");
    let (place, aside_text) = (worktree.to_str().unwrap(), aside.to_str().unwrap());
    let before = names(&worktree);
    assert!(script(SET_ASIDE, &[place, aside_text]).status.success());
    // Nothing in the worktrees' folder can be removed or renamed.
    mode(&folder, 0o500);
    let back = script(PUT_BACK, &[aside_text, place, kept.to_str().unwrap()]);
    mode(&folder, 0o700);
    assert_eq!(back.status.code(), Some(0), "{back:?}");
    assert_eq!(names(&worktree), before);
    assert!(aside.exists() && names(&aside).is_empty());
    assert!(!kept.exists());
}
