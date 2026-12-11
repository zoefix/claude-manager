//! Clearing closed tasks' worktrees at the person's word, and git's record of those whose
//! folders are gone (2147D2GJ).

use cm_proto::CrewWorktreeStays;
use pretty_assertions::assert_eq;

use super::*;
use crate::crew::git::{Stays, Trees};

fn listed(repo: &Path) -> String {
    git(repo, &["worktree", "list", "--porcelain"])
}

impl Fixture {
    async fn clear(&self, id: &str, placed: &Placed, is_merged: bool) -> Option<Stays> {
        self.repos
            .clear(
                self.goal.clone(),
                task(id, Some(placed)),
                is_merged,
                Arc::new(|| true),
            )
            .await
            .unwrap()
    }
}

/// 2147D2GJ.
#[tokio::test]
async fn only_the_crews_worktrees_whose_folders_are_gone_are_forgotten() {
    let mut fixture = fixture();
    let gone = fixture.place("taaaaa").await;
    let there = fixture.place("tbbbbb").await;
    let locked = fixture.place("tccccc").await;
    let path = |placed: &Placed| placed.worktree.to_str().unwrap().to_owned();
    git(&fixture.repo, &["worktree", "lock", &path(&locked)]);
    let theirs = fixture.repo.join(".claude/worktrees/agent-1");
    git(
        &fixture.repo,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            theirs.to_str().unwrap(),
        ],
    );
    for folder in [&gone.worktree, &locked.worktree, &theirs] {
        std::fs::remove_dir_all(folder).unwrap();
    }

    let forgotten = fixture
        .repos
        .forget_vanished(fixture.goal.clone())
        .await
        .unwrap();
    assert_eq!(forgotten, 1);
    let now = listed(&fixture.repo);
    assert!(!now.contains(&path(&gone)), "{now}");
    for kept in [path(&there), path(&locked), theirs.display().to_string()] {
        assert!(now.contains(&kept), "{kept}: {now}");
    }
    assert!(has_branch(&fixture.repo, gone.branch.as_deref().unwrap()));
}

/// 2147D2GJ: all at once, and stricter than the background clean-up.
#[tokio::test]
async fn clearing_closed_worktrees_keeps_every_one_in_doubt() {
    let mut fixture = fixture();
    fixture.goal.keeps_merged = true;
    let merged = fixture.place("taaaaa").await;
    commit(&merged.worktree, "a2.txt", "two\n");
    assert!(matches!(
        fixture.merge("taaaaa", &merged).await,
        Ok(Merged::Done { .. })
    ));
    assert!(merged.worktree.exists(), "kept, as the project asks");

    let changed = fixture.place("tbbbbb").await;
    write(&changed.worktree, "b.txt", "not committed\n");
    let unmerged = fixture.place("tccccc").await;
    commit(&unmerged.worktree, "c.txt", "not merged\n");
    let elsewhere = fixture.place("tddddd").await;
    git(&elsewhere.worktree, &["checkout", "-q", "--detach"]);

    assert_eq!(
        fixture.clear("tbbbbb", &changed, false).await,
        Some(Stays::because(CrewWorktreeStays::Uncommitted))
    );
    let stays = fixture.clear("tccccc", &unmerged, false).await.unwrap();
    assert_eq!(stays.why, CrewWorktreeStays::Unmerged);
    for (id, placed) in [("tbbbbb", &changed), ("tccccc", &unmerged)] {
        assert!(placed.worktree.exists(), "{id}");
        assert!(has_branch(&fixture.repo, placed.branch.as_deref().unwrap()));
    }
    let stays = fixture.clear("tddddd", &elsewhere, false).await.unwrap();
    assert_eq!(stays.why, CrewWorktreeStays::Other);
    assert!(elsewhere.worktree.exists());
    assert_eq!(
        std::fs::read_to_string(changed.worktree.join("b.txt")).unwrap(),
        "not committed\n"
    );

    assert_eq!(fixture.clear("taaaaa", &merged, true).await, None);
    assert!(!merged.worktree.exists());
    assert!(!listed(&fixture.repo).contains(merged.worktree.to_str().unwrap()));
    assert!(!has_branch(
        &fixture.repo,
        merged.branch.as_deref().unwrap()
    ));
}
