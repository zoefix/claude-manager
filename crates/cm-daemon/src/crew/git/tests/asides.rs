//! What a clean-up left beside the worktrees it removed, in the way of the next ones (GQQ0YZN0).

use std::os::unix::fs::PermissionsExt;

use pretty_assertions::assert_eq;

use super::*;

fn mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// A landed goal's worktree, removed, as a clean-up on Windows could leave it.
fn landed(fixture: &Fixture) -> PathBuf {
    let goal = fixture.repo.join(".claude/worktrees/cm-goal-oaaaaa");
    git(
        &fixture.repo,
        &["worktree", "remove", goal.to_str().unwrap()],
    );
    goal
}

/// GQQ0YZN0: the folders could be neither renamed nor removed, and the next task was refused.
#[tokio::test]
async fn what_a_clean_up_could_not_take_away_is_in_the_way_of_no_worktree() {
    let mut fixture = fixture();
    fixture.place("taaaaa").await;
    let goal = landed(&fixture);
    let at = |name: &str| goal.with_file_name(name);
    // Emptied, and not removed.
    std::fs::create_dir(at(".cm-task-aside.cm-goal-oaaaaa.0a1b2c")).unwrap();
    // Not renamed, as its new name is taken, and not all of it can be deleted.
    let stale = at(".cm-task-aside.cm-goal-oaaaaa.0d0e0f");
    std::fs::create_dir_all(stale.join("held")).unwrap();
    write(&stale, "stale.txt", "x\n");
    write(&stale.join("held"), "open.txt", "x\n");
    mode(&stale.join("held"), 0o500);
    std::fs::create_dir(at(".cm-task-gone.cm-goal-oaaaaa.0d0e0f")).unwrap();
    // Kept, and emptied by hand.
    std::fs::create_dir(at(".cm-task-kept.cm-goal-oaaaaa.0a0a0a")).unwrap();

    let placed = fixture.place("tbbbbb").await;
    assert!(goal.join("a.txt").exists());
    assert!(!at(".cm-task-aside.cm-goal-oaaaaa.0a1b2c").exists());
    assert!(!at(".cm-task-kept.cm-goal-oaaaaa.0a0a0a").exists());
    assert!(stale.join(".cm-task-gone.0d0e0f").exists(), "marked");

    // Neither a merge nor the clean-up after it puts it back.
    commit(&placed.worktree, "b.txt", "two\n");
    assert!(matches!(
        fixture.merge("tbbbbb", &placed).await,
        Ok(Merged::Done { .. })
    ));
    assert!(!goal.join("stale.txt").exists());
    assert!(!goal.join("held").exists());
    // Being deleted still, renamed once the name it was to have is free.
    let gone = at(".cm-task-gone.cm-goal-oaaaaa.0d0e0f");
    let held = [stale.join("held"), gone.join("held")];
    let held: Vec<_> = held.iter().filter(|held| held.exists()).collect();
    assert_eq!(held.len(), 1, "{held:?}");
    mode(held[0], 0o700);
}

/// GQQ0YZN0: what can be neither renamed nor marked as being deleted stops a worktree made
/// again at its place, saying what to do.
#[tokio::test]
async fn what_cannot_be_marked_as_deleted_is_named() {
    let mut fixture = fixture();
    fixture.place("taaaaa").await;
    let goal = landed(&fixture);
    let stale = goal.with_file_name(".cm-task-aside.cm-goal-oaaaaa.0d0e0f");
    std::fs::create_dir(&stale).unwrap();
    write(&stale, "stale.txt", "x\n");
    std::fs::create_dir(goal.with_file_name(".cm-task-gone.cm-goal-oaaaaa.0d0e0f")).unwrap();
    mode(&stale, 0o500);

    let refused = fixture
        .repos
        .place(fixture.goal.clone(), task("tbbbbb", None))
        .await;
    mode(&stale, 0o700);
    let said = refused.unwrap_err();
    assert!(
        said.contains(".cm-task-aside.cm-goal-oaaaaa.0d0e0f could not be deleted"),
        "{said}"
    );
    fixture.place("tbbbbb").await;
    assert!(!goal.join("stale.txt").exists());
}
