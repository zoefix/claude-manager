//! A goal that starts from the branch chosen for it rather than the one its folder is on.

use pretty_assertions::assert_eq;

use super::*;

/// The repository gets `release`, one commit ahead of `main`, which the folder stays on.
fn with_release(fixture: &Fixture) -> String {
    git(&fixture.repo, &["checkout", "-q", "-b", "release"]);
    let release = commit(&fixture.repo, "r.txt", "release\n");
    git(&fixture.repo, &["checkout", "-q", "main"]);
    release
}

/// SRPTGR5E.
#[tokio::test]
async fn a_goal_starts_from_the_branch_chosen_and_lands_only_there() {
    let mut fixture = fixture();
    let release = with_release(&fixture);
    fixture.goal.placed.work_branch = Some("release".into());

    let placed = fixture.place("taaaaa").await;
    assert_eq!(placed.goal.work_branch.as_deref(), Some("release"));
    assert_eq!(placed.goal.base.as_deref(), Some(release.as_str()));
    assert!(placed.worktree.join("r.txt").exists());
    assert_eq!(
        git(&fixture.repo, &["branch", "--show-current"]),
        "main",
        "the folder stays where it is"
    );

    commit(&placed.worktree, "b.txt", "two\n");
    fixture.merge("taaaaa", &placed).await.unwrap();
    assert_eq!(
        fixture.repos.land(fixture.goal.clone()).await.unwrap(),
        Landed::Blocked {
            into: "release".into(),
            problem: CrewLandingProblem::BranchChanged,
            files: Vec::new(),
        }
    );
    let main = git(&fixture.repo, &["rev-parse", "main"]);

    git(&fixture.repo, &["checkout", "-q", "release"]);
    let landed = fixture.repos.land(fixture.goal.clone()).await.unwrap();
    let Landed::Done { into, commit: at } = landed else {
        panic!("{landed:?}");
    };
    assert_eq!(into, "release");
    assert_eq!(git(&fixture.repo, &["rev-parse", "release"]), at);
    assert_eq!(git(&fixture.repo, &["rev-parse", "main"]), main);
}

/// SRPTGR5E.
#[tokio::test]
async fn a_goal_without_a_chosen_branch_starts_from_the_folders_and_one_gone_says_so() {
    let mut fixture = fixture();
    with_release(&fixture);
    let placed = fixture.place("taaaaa").await;
    assert_eq!(placed.goal.work_branch.as_deref(), Some("main"));
    assert!(!placed.worktree.join("r.txt").exists());

    let mut fixture = super::fixture();
    fixture.goal.placed.work_branch = Some("gone".into());
    let error = fixture
        .repos
        .place(fixture.goal.clone(), task("taaaaa", None))
        .await
        .unwrap_err();
    assert!(error.contains("starts from gone"), "{error}");
    assert!(!has_branch(&fixture.repo, "cm/goal/oaaaaa"));
}

/// SRPTGR5E.
#[tokio::test]
async fn the_branches_a_goal_may_start_from_are_read_from_the_repository() {
    let fixture = fixture();
    with_release(&fixture);
    let folder = fixture.repo.display().to_string();
    let found = fixture
        .repos
        .branches(folder.clone(), vec![folder])
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.current.as_deref(), Some("main"));
    assert_eq!(
        found.branches,
        vec!["main".to_owned(), "release".to_owned()]
    );
}
