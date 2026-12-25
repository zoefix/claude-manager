use super::*;
use crate::chat::worktree_paths::is_worktree;

const FOLDER: &str = "/Users/someone/app";

fn status(path: &str, name: &str, is_managed: bool) -> wire::SessionWorktree {
    wire::SessionWorktree {
        path: path.into(),
        name: name.into(),
        branch: Some(format!("worktree-{name}")),
        is_managed,
        changes: None,
        insertions: None,
        deletions: None,
        ahead: None,
    }
}

fn launched(name: Option<&str>) -> Option<WorktreeLaunch> {
    Some(WorktreeLaunch {
        name: name.map(str::to_owned),
        ..WorktreeLaunch::default()
    })
}

#[tokio::test(start_paused = true)]
async fn asks_the_bridge_and_announces_a_worktree_it_started_in_once() {
    let mut follow = WorktreeFollow::new(FOLDER, launched(Some("feat")));
    let path = format!("{FOLDER}/.claude/worktrees/feat");
    follow.reported(&path, Instant::now());
    assert_eq!(follow.next(Instant::now()).as_deref(), Some(path.as_str()));
    follow.asked("w-1".into(), Instant::now());
    follow.answered("w-0", Some(&status(&path, "feat", true)));
    assert!(follow.take_facts().is_empty(), "a stale answer");
    follow.answered("w-1", Some(&status(&path, "feat", true)));
    let facts = follow.take_facts();
    assert!(matches!(&facts[0], Fact::Worktree(Some(worktree)) if worktree.name == "feat"));
    assert!(matches!(
        &facts[1],
        Fact::StartedInWorktree { change: WorktreeChange::Created, name, .. } if name == "feat"
    ));
    follow.reported(&format!("{path}/src"), Instant::now());
    assert_eq!(follow.due(), None, "still in the same worktree");
    follow.reported(FOLDER, Instant::now());
    assert!(matches!(
        follow.take_facts().as_slice(),
        [Fact::Worktree(None)]
    ));
    assert_eq!(follow.name(), None);
}

#[tokio::test(start_paused = true)]
async fn guesses_from_the_launch_when_the_bridge_is_slow_and_asks_again() {
    let mut follow = WorktreeFollow::new(FOLDER, launched(None));
    let path = format!("{FOLDER}/.claude/worktrees/bold-cat");
    follow.reported(&format!("{path}/src"), Instant::now());
    let asked = follow.next(Instant::now()).unwrap();
    follow.asked("w-1".into(), Instant::now());
    assert_eq!(follow.next(Instant::now()), None, "not due yet");
    tokio::time::advance(ANSWER_WAIT).await;
    assert_eq!(follow.next(Instant::now()), None);
    let facts = follow.take_facts();
    assert!(matches!(&facts[0], Fact::Worktree(Some(worktree)) if worktree.path == path));
    assert!(matches!(&facts[1], Fact::StartedInWorktree { .. }));
    tokio::time::advance(Duration::from_millis(RETRY_MS[0])).await;
    assert_eq!(follow.next(Instant::now()), Some(asked));
    follow.asked("w-2".into(), Instant::now());
    follow.answered("w-2", Some(&status(&path, "bold-cat", true)));
    let facts = follow.take_facts();
    assert_eq!(facts.len(), 1, "announced once: {facts:?}");
}

#[tokio::test(start_paused = true)]
async fn claims_no_worktree_for_a_session_not_launched_in_one() {
    let mut follow = WorktreeFollow::new(FOLDER, None);
    follow.reported(&format!("{FOLDER}/.claude/worktrees/x"), Instant::now());
    follow.next(Instant::now()).unwrap();
    follow.asked("w-1".into(), Instant::now());
    tokio::time::advance(ANSWER_WAIT).await;
    follow.next(Instant::now());
    assert!(matches!(
        follow.take_facts().as_slice(),
        [Fact::Worktree(None)]
    ));
    for _ in 0..RETRY_MS.len() {
        let due = follow.due().unwrap();
        tokio::time::advance(due - Instant::now()).await;
        assert!(follow.next(Instant::now()).is_some());
        follow.asked("w-n".into(), Instant::now());
        tokio::time::advance(ANSWER_WAIT).await;
        follow.next(Instant::now());
    }
    assert_eq!(follow.due(), None, "it gives up after the last retry");
}

/// Where the follower says `claude` made a worktree, once the bridge said that the session
/// launched with `launch` is in `worktree`.
fn made_in(launch: Option<WorktreeLaunch>, worktree: &wire::SessionWorktree) -> Option<String> {
    let mut follow = WorktreeFollow::new(FOLDER, launch);
    follow.reported(&worktree.path, Instant::now());
    follow.next(Instant::now()).unwrap();
    assert_eq!(follow.take_made(), None, "not known yet");
    follow.asked("w-1".into(), Instant::now());
    follow.answered("w-1", Some(worktree));
    let made = follow.take_made();
    assert_eq!(follow.take_made(), None, "told once");
    made.map(|made| made.path)
}

#[tokio::test(start_paused = true)]
async fn tells_which_worktree_claude_made_and_named_itself() {
    let path = format!("{FOLDER}/.claude/worktrees/bold-cat");
    let managed = status(&path, "bold-cat", true);
    assert_eq!(made_in(launched(None), &managed), Some(path.clone()));
    assert_eq!(made_in(None, &managed), None, "launched in none");
    assert_eq!(
        made_in(launched(Some("bold-cat")), &managed),
        None,
        "the tab chose it"
    );
    assert_eq!(
        made_in(launched(None), &status(&path, "bold-cat", false)),
        None,
        "not one of the CLI's"
    );
    assert_eq!(
        made_in(launched(None), &status(&path, "bold/cat", true)),
        None,
        "no name `--worktree` takes"
    );

    // The bridge is slow: the directory says it.
    let mut follow = WorktreeFollow::new(FOLDER, launched(None));
    follow.reported(&format!("{path}/src"), Instant::now());
    follow.next(Instant::now()).unwrap();
    follow.asked("w-1".into(), Instant::now());
    tokio::time::advance(ANSWER_WAIT).await;
    follow.next(Instant::now());
    let made = follow.take_made().unwrap();
    assert_eq!((made.name.as_str(), made.path), ("bold-cat", path));
}

#[test]
fn a_worktree_is_there_while_it_holds_its_git_file() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = cm_model::guest_path(dir.path()).unwrap();
    assert!(!is_worktree(&path), "what a removal left behind");
    std::fs::write(dir.path().join(".git"), "gitdir: /r/.git/worktrees/a").unwrap();
    assert!(is_worktree(&path));
    drop(dir);
    assert!(!is_worktree(&path));
}

#[test]
fn names_paths_as_linux_does() {
    assert_eq!(guest_folder("/Users/a").as_deref(), Some("/Users/a"));
    assert_eq!(
        guest_folder(r"C:\Users\a\proj").as_deref(),
        Some("/mnt/cm-host/c/Users/a/proj")
    );
    assert_eq!(
        guest_folder(r"\\?\D:\x").as_deref(),
        Some("/mnt/cm-host/d/x")
    );
    assert_eq!(guest_folder(r"D:\").as_deref(), Some("/mnt/cm-host/d"));
    for unseen in [r"C:\a\..\b", r"\\server\share\app", "C:app"] {
        assert_eq!(guest_folder(unseen), None, "{unseen}");
    }
    assert_eq!(
        guest_path("src/../lib", "/Users/a").as_deref(),
        Some("/Users/a/lib")
    );
    assert_eq!(guest_path("~/x", "/Users/a"), None);
    assert_eq!(guest_path("/../..", "/Users/a"), None);
    assert_eq!(
        launched_worktree(
            "/r/.claude/worktrees/a/.claude/worktrees/b/x",
            "/r/.claude/worktrees/a",
            None
        ),
        Some((
            "/r/.claude/worktrees/a/.claude/worktrees/b".into(),
            "b".into()
        ))
    );
    assert_eq!(
        launched_worktree("/r/.claude/worktrees/a", "/r", Some("b")),
        None
    );
    assert!(is_in("/a/b/c", "/a/b/") && !is_in("/a/bc", "/a/b"));
}
