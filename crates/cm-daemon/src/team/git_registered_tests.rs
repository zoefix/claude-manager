use std::path::{Path, PathBuf};
use std::process::Command;

use pretty_assertions::assert_eq;

use super::*;
use crate::team::git::worktrees::listed_at;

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

fn repository() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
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
    (dir, repo)
}

fn add(repo: &Path, worktree: &Path, rest: &[&str]) {
    let mut args = vec!["worktree", "add", "-q"];
    args.extend(rest);
    args.push(worktree.to_str().unwrap());
    git(repo, &args);
}

/// As git lists it, with its commit only when it is on no branch.
fn as_git_lists(repo: &Path, worktree: &Path) -> Option<Listed> {
    let listing = git(repo, &["worktree", "list", "--porcelain"]);
    listed_at(&listing, worktree.to_str().unwrap()).map(|mut listed| {
        if listed.branch.is_some() {
            listed.head = None;
        }
        listed
    })
}

/// 2147D2GJ.
#[test]
fn what_is_read_of_gits_files_is_what_git_lists() {
    let (_dir, repo) = repository();
    let trees = repo.join(".claude/worktrees");
    let on_branch = trees.join("cm-task-t0001");
    add(&repo, &on_branch, &["-b", "cm/t0001"]);
    let detached = trees.join("cm-task-t0002");
    add(&repo, &detached, &["--detach"]);
    let locked = trees.join("cm-task-t0003");
    add(
        &repo,
        &locked,
        &["-b", "cm/t0003", "--lock", "--reason", " in use "],
    );
    let locked_gone = trees.join("cm-task-t0004");
    add(&repo, &locked_gone, &["-b", "cm/t0004", "--lock"]);
    std::fs::remove_dir_all(&locked_gone).unwrap();
    let gone = trees.join("cm-task-t0005");
    add(&repo, &gone, &["-b", "cm/t0005"]);
    std::fs::remove_dir_all(&gone).unwrap();
    // Same name, so git numbers its folder.
    let twin = repo.join("elsewhere/cm-task-t0001");
    add(&repo, &twin, &["-b", "cm/twin"]);
    let moved = trees.join("cm-task-t0006");
    add(&repo, &moved, &["-b", "cm/t0006"]);
    let moved_to = trees.join("cm-task-t0007");
    git(
        &repo,
        &[
            "worktree",
            "move",
            moved.to_str().unwrap(),
            moved_to.to_str().unwrap(),
        ],
    );

    let all = [
        &on_branch,
        &detached,
        &locked,
        &locked_gone,
        &gone,
        &twin,
        &moved,
        &moved_to,
        &trees.join("cm-task-never"),
    ];
    for worktree in all {
        assert_eq!(
            registered_at(&repo, worktree),
            Some(as_git_lists(&repo, worktree)),
            "{}",
            worktree.display()
        );
    }
    assert!(repo.join(".git/worktrees/cm-task-t00011").is_dir());
    assert_eq!(
        registered_at(&repo, &locked).unwrap().unwrap().lock,
        Some("in use".to_owned())
    );
    assert!(registered_at(&repo, &gone).unwrap().unwrap().is_prunable);

    let listing = git(&repo, &["worktree", "list", "--porcelain"]);
    let mut listed: Vec<&str> = listing
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .filter(|path| *path != repo.to_str().unwrap())
        .collect();
    listed.sort_unstable();
    let mut read: Vec<String> = registered(&repo)
        .unwrap()
        .into_iter()
        .map(|found| found.path)
        .collect();
    read.sort();
    assert_eq!(read, listed);
}

#[test]
fn a_repository_without_worktrees_has_none_registered() {
    let (_dir, repo) = repository();
    assert_eq!(registered(&repo), Some(Vec::new()));
    let worktree = repo.join(".claude/worktrees/cm-task-t0001");
    assert_eq!(registered_at(&repo, &worktree), Some(None));
}

/// A `.git` copied into another folder names a worktree that is not there.
#[test]
fn a_worktree_is_where_git_has_it_not_where_a_git_file_points() {
    let (_dir, repo) = repository();
    let worktree = repo.join(".claude/worktrees/cm-task-t0001");
    add(&repo, &worktree, &["-b", "cm/t0001"]);
    let copy = repo.join(".claude/worktrees/cm-task-t0002");
    std::fs::create_dir_all(&copy).unwrap();
    std::fs::copy(worktree.join(".git"), copy.join(".git")).unwrap();

    assert_eq!(registered_at(&repo, &copy), Some(None));
    assert_eq!(as_git_lists(&repo, &copy), None);
}

#[test]
fn what_git_files_do_not_say_for_sure_is_left_to_git() {
    let (_dir, repo) = repository();
    let worktree = repo.join(".claude/worktrees/cm-task-t0001");
    add(&repo, &worktree, &["-b", "cm/t0001"]);
    let admin = repo.join(".git/worktrees/cm-task-t0001");

    assert_eq!(registered_at(&repo, &repo), None, "the repository's own");

    std::fs::write(admin.join("HEAD"), "not a ref\n").unwrap();
    assert_eq!(registered_at(&repo, &worktree), None, "an unreadable HEAD");
    std::fs::write(admin.join("HEAD"), "ref: refs/heads/cm/t0001\n").unwrap();

    std::fs::write(
        admin.join("gitdir"),
        "../../../.claude/worktrees/cm-task-t0001/.git\n",
    )
    .unwrap();
    assert_eq!(registered(&repo), None, "a relative gitdir");
    std::fs::remove_file(admin.join("gitdir")).unwrap();
    std::os::unix::fs::symlink("/etc/hosts", admin.join("gitdir")).unwrap();
    assert_eq!(registered(&repo), None, "a linked gitdir");
    std::fs::remove_file(admin.join("gitdir")).unwrap();
    assert_eq!(
        registered(&repo),
        Some(Vec::new()),
        "no gitdir: git lists none"
    );

    std::os::unix::fs::symlink(&admin, repo.join(".git/worktrees/linked")).unwrap();
    assert_eq!(registered(&repo), None, "a linked folder of git's");
}
