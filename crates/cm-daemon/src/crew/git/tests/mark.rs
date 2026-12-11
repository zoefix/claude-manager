//! The mark of where a task's worktree stands, read from what git holds and what is not
//! committed yet.

use pretty_assertions::assert_eq;

use super::*;

impl Fixture {
    async fn mark_of(&self, placed: &Placed) -> String {
        self.repos
            .mark(self.goal.clone(), task("taaaaa", Some(placed)))
            .await
            .unwrap()
            .expect("a worktree of its own")
    }
}

#[tokio::test]
async fn every_change_to_what_is_not_committed_and_every_commit_moves_the_mark() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    let start = fixture.mark_of(&placed).await;
    assert_eq!(fixture.mark_of(&placed).await, start, "nothing changed");

    write(&placed.worktree, "new.txt", "one\n");
    let untracked = fixture.mark_of(&placed).await;
    assert_ne!(untracked, start);
    write(&placed.worktree, "new.txt", "two\n");
    let again = fixture.mark_of(&placed).await;
    assert_ne!(again, untracked, "an untracked file edited again");

    write(&placed.worktree, "a.txt", "uno\n");
    let edited = fixture.mark_of(&placed).await;
    write(&placed.worktree, "a.txt", "dos\n");
    let same_counts = fixture.mark_of(&placed).await;
    assert_ne!(same_counts, edited, "one line for another");

    std::fs::write(placed.worktree.join("b.bin"), [0_u8, 1, 2]).unwrap();
    let binary = fixture.mark_of(&placed).await;
    std::fs::write(placed.worktree.join("b.bin"), [0_u8, 1, 3]).unwrap();
    assert_ne!(fixture.mark_of(&placed).await, binary, "a binary file");

    git(&placed.worktree, &["add", "--all"]);
    git(&placed.worktree, &["commit", "-qm", "work"]);
    let committed = fixture.mark_of(&placed).await;
    assert_ne!(committed, start);
    assert_eq!(fixture.mark_of(&placed).await, committed);

    std::fs::remove_file(placed.worktree.join("a.txt")).unwrap();
    assert_ne!(
        fixture.mark_of(&placed).await,
        committed,
        "a file taken away"
    );
}
