//! What the goal's branch changed that a task's branch has not taken in.

use pretty_assertions::assert_eq;

use super::*;

impl Fixture {
    async fn behind_of(&self, task: TaskGit) -> Vec<String> {
        let mut files = self.repos.behind(self.goal.clone(), task).await.unwrap();
        files.sort();
        files
    }
}

#[tokio::test]
async fn what_the_goals_branch_changed_is_behind_until_the_task_takes_it_in() {
    let mut fixture = fixture();
    let mine = fixture.place("taaaaa").await;
    commit(&mine.worktree, "a.txt", "mine\n");
    let theirs = fixture.place("tbbbbb").await;
    commit(&theirs.worktree, "b.txt", "theirs\n");
    commit(&theirs.worktree, "c.txt", "theirs\n");
    assert!(
        fixture
            .behind_of(task("taaaaa", Some(&mine)))
            .await
            .is_empty()
    );

    fixture.merge("tbbbbb", &theirs).await.unwrap();
    let behind = fixture.behind_of(task("taaaaa", Some(&mine))).await;
    assert_eq!(behind, ["b.txt", "c.txt"], "not its own a.txt");

    git(
        &mine.worktree,
        &["merge", "-q", "--no-edit", "cm/goal/oaaaaa"],
    );
    assert!(
        fixture
            .behind_of(task("taaaaa", Some(&mine)))
            .await
            .is_empty()
    );

    let mut in_goal = task("tccccc", None);
    in_goal.workspace = CrewWorkspace::Goal;
    assert!(fixture.behind_of(in_goal).await.is_empty());
}
