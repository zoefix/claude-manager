//! Goals' and tasks' git on real repositories in temporary folders.
// The test Linux runs git and Mac paths.
#![cfg(unix)]

mod asides;
mod base;
mod behind;
mod clear;
mod fork;
mod looks;
mod mark;
mod scans;
mod starts;
mod sweep;
mod trees;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{CrewLandingProblem, CrewWorkspace};
use cm_store::Store;
use pretty_assertions::assert_eq;

use super::{
    Cleaned, GoalGit, GoalPlaced, Keeping, Landed, LinuxRepos, Merged, Placed, Repos, Still, Swept,
    TaskGit,
};
use crate::crew::tests::{account, setup, share};
use crate::events::EventBus;
use crate::store_handle::StoreHandle;
use crate::team::integration::tests::local::LocalLinux;

struct Fixture {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    repos: LinuxRepos,
    store: StoreHandle,
    linux: Arc<LocalLinux>,
    goal: GoalGit,
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = cm_platform::std_child_output(
        Command::new("git")
            .args([
                "-c",
                "user.name=Tester",
                "-c",
                "user.email=tester@example.invalid",
                // Only the project's own git would run its hooks.
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .current_dir(cwd)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null"),
    )
    .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn write(folder: &Path, file: &str, text: &str) {
    std::fs::write(folder.join(file), text).unwrap();
}

fn commit(folder: &Path, file: &str, text: &str) -> String {
    write(folder, file, text);
    git(folder, &["add", "--all"]);
    git(folder, &["commit", "-qm", file]);
    git(folder, &["rev-parse", "HEAD"])
}

fn has_branch(repo: &Path, branch: &str) -> bool {
    git(
        repo,
        &["branch", "--list", branch, "--format=%(refname:short)"],
    ) == branch
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let repo = root.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    commit(&repo, "a.txt", "one\n");
    // A project hook on this computer would say so.
    let hook = repo.join(".git/hooks/pre-commit");
    write(
        hook.parent().unwrap(),
        "pre-commit",
        "#!/bin/sh\ntouch HOOK_RAN\n",
    );
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut store = Store::open_in_memory().unwrap();
    let lead = account(&mut store, "Boss");
    share(&mut store, &repo, &[lead]);
    let store = StoreHandle::new(store);
    let linux = LocalLinux::new();
    let repos = repos(&root, &store, &linux);
    Fixture {
        goal: GoalGit {
            id: "oaaaaa".into(),
            title: "Ship".into(),
            folder: repo.display().to_string(),
            folders: vec![repo.display().to_string()],
            placed: GoalPlaced::default(),
            is_worktree_used: false,
            keeps_merged: false,
            accounts: vec![lead],
        },
        _dir: dir,
        repo,
        repos,
        store,
        linux,
    }
}

fn repos(root: &Path, store: &StoreHandle, linux: &Arc<LocalLinux>) -> LinuxRepos {
    let made = setup(root, store, &EventBus::new(), linux);
    LinuxRepos::new(store.clone(), made.linux, made.team)
}

fn task(id: &str, placed: Option<&Placed>) -> TaskGit {
    TaskGit {
        id: id.into(),
        title: "Do it".into(),
        member: "Front End".into(),
        workspace: CrewWorkspace::Own,
        branch: placed.and_then(|placed| placed.branch.clone()),
        base: placed.and_then(|placed| placed.base.clone()),
        worktree: placed.map(|placed| placed.worktree.display().to_string()),
        from: None,
        is_finished: false,
        is_review: false,
    }
}

impl Fixture {
    /// Places a task and keeps where the goal is, as the crew does.
    async fn place(&mut self, id: &str) -> Placed {
        let placed = self
            .repos
            .place(self.goal.clone(), task(id, None))
            .await
            .unwrap();
        self.goal.placed = placed.goal.clone();
        placed
    }

    async fn merge(&self, id: &str, placed: &Placed) -> Result<Merged, String> {
        self.repos
            .merge(self.goal.clone(), task(id, Some(placed)))
            .await
    }

    fn goal_head(&self) -> String {
        git(&self.repo, &["rev-parse", "cm/goal/oaaaaa"])
    }
}

#[tokio::test]
async fn a_task_gets_a_branch_and_a_worktree_of_the_goals() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    assert_eq!(placed.branch.as_deref(), Some("cm/front-end-taaaaa"));
    assert_eq!(
        placed.worktree,
        fixture.repo.join(".claude/worktrees/cm-front-end-taaaaa")
    );
    assert_eq!(placed.goal.branch.as_deref(), Some("cm/goal/oaaaaa"));
    assert_eq!(placed.goal.work_branch.as_deref(), Some("main"));
    assert!(
        fixture
            .repo
            .join(".claude/worktrees/cm-goal-oaaaaa/a.txt")
            .exists()
    );
    assert!(placed.worktree.join("a.txt").exists());
    assert_eq!(
        git(&fixture.repo, &["status", "--porcelain"]),
        "",
        "kept out of sight"
    );

    // Placed again, it is the same; gone, it is made again from its branch.
    let done = commit(&placed.worktree, "b.txt", "two\n");
    let again = fixture
        .repos
        .place(fixture.goal.clone(), task("taaaaa", Some(&placed)))
        .await
        .unwrap();
    assert_eq!(
        (&again.worktree, &again.base),
        (&placed.worktree, &placed.base)
    );
    git(
        &fixture.repo,
        &[
            "worktree",
            "remove",
            "--force",
            placed.worktree.to_str().unwrap(),
        ],
    );
    let again = fixture
        .repos
        .place(fixture.goal.clone(), task("taaaaa", Some(&placed)))
        .await
        .unwrap();
    assert_eq!(git(&again.worktree, &["rev-parse", "HEAD"]), done);

    let goal_task = TaskGit {
        workspace: CrewWorkspace::Goal,
        ..task("tbbbbb", None)
    };
    let research = fixture
        .repos
        .place(fixture.goal.clone(), goal_task)
        .await
        .unwrap();
    assert!(research.worktree.ends_with("cm-goal-oaaaaa") && research.branch.is_none());
}

#[tokio::test]
async fn a_merge_commits_leftovers_as_the_member_and_cleans_up() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    commit(&placed.worktree, "b.txt", "two\n");
    write(&placed.worktree, "left.txt", "not committed\n");
    std::fs::create_dir_all(placed.worktree.join(".cm-attachments")).unwrap();
    write(&placed.worktree.join(".cm-attachments"), "x.png", "picture");
    let changes = fixture
        .repos
        .changes(fixture.goal.clone(), task("taaaaa", Some(&placed)))
        .await
        .unwrap();
    assert_eq!((changes.files, changes.insertions), (1, 1));
    let merged = fixture.merge("taaaaa", &placed).await.unwrap();
    let Merged::Done {
        commit: at,
        cleaned,
    } = merged
    else {
        panic!("{merged:?}");
    };
    assert_eq!(
        (at.as_str(), cleaned),
        (fixture.goal_head().as_str(), Cleaned::GONE)
    );
    let worktree = fixture.repo.join(".claude/worktrees/cm-goal-oaaaaa");
    assert!(worktree.join("left.txt").exists() && worktree.join("b.txt").exists());
    assert!(
        !worktree.join(".cm-attachments").exists(),
        "pictures are no work"
    );
    assert!(!placed.worktree.exists());
    assert!(!has_branch(&fixture.repo, "cm/front-end-taaaaa"));
    let author = git(
        &fixture.repo,
        &["log", "-1", "--format=%an", "--", "left.txt"],
    );
    assert_eq!(author, "", "main has none of it yet");
    let author = git(
        &worktree,
        &["log", "-1", "--format=%an <%ae>", "--", "left.txt"],
    );
    assert_eq!(
        author,
        "Front End (Claude Manager) <front-end@claude-manager.invalid>"
    );
    assert!(!worktree.join("HOOK_RAN").exists() && !fixture.repo.join("HOOK_RAN").exists());
    assert_eq!(git(&fixture.repo, &["branch", "--show-current"]), "main");
    assert!(
        !fixture.repo.join("b.txt").exists(),
        "the folder is as it was"
    );

    // Nothing new: accepted, cleaned up too.
    let placed = fixture.place("tbbbbb").await;
    assert_eq!(
        fixture.merge("tbbbbb", &placed).await.unwrap(),
        Merged::Nothing(Cleaned::GONE)
    );
    assert!(!placed.worktree.exists());
}

#[tokio::test]
async fn a_conflict_names_the_files_and_changes_nothing() {
    let mut fixture = fixture();
    let first = fixture.place("taaaaa").await;
    let second = fixture.place("tbbbbb").await;
    commit(&first.worktree, "a.txt", "first\n");
    commit(&second.worktree, "a.txt", "second\n");
    fixture.merge("taaaaa", &first).await.unwrap();
    let before = fixture.goal_head();
    assert_eq!(
        fixture.merge("tbbbbb", &second).await.unwrap(),
        Merged::Conflict(vec!["a.txt".into()])
    );
    assert_eq!(fixture.goal_head(), before);
    let worktree = fixture.repo.join(".claude/worktrees/cm-goal-oaaaaa");
    assert_eq!(git(&worktree, &["status", "--porcelain"]), "");
    assert!(second.worktree.exists(), "the task's work stays");

    // Resolved in its own worktree, it merges.
    let merging = cm_platform::std_child_output(
        Command::new("git")
            .args(["-c", "user.name=Tester"])
            .args(["-c", "user.email=tester@example.invalid"])
            .args(["merge", "-q", "cm/goal/oaaaaa"])
            .current_dir(&second.worktree),
    )
    .unwrap();
    assert!(!merging.status.success());
    write(&second.worktree, "a.txt", "both\n");
    git(&second.worktree, &["add", "a.txt"]);
    git(&second.worktree, &["commit", "-qm", "resolved"]);
    assert!(matches!(
        fixture.merge("tbbbbb", &second).await.unwrap(),
        Merged::Done { .. }
    ));
}

#[tokio::test]
async fn the_work_branchs_commits_come_in_before_a_merge() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    commit(&placed.worktree, "b.txt", "two\n");
    commit(&fixture.repo, "main.txt", "by the person\n");
    fixture.merge("taaaaa", &placed).await.unwrap();
    let worktree = fixture.repo.join(".claude/worktrees/cm-goal-oaaaaa");
    assert!(worktree.join("main.txt").exists());

    // A work branch in conflict stops no merge of the goal's own.
    let placed = fixture.place("tbbbbb").await;
    commit(&placed.worktree, "c.txt", "three\n");
    commit(&fixture.repo, "b.txt", "the person's\n");
    assert!(matches!(
        fixture.merge("tbbbbb", &placed).await.unwrap(),
        Merged::Done { .. }
    ));
    assert_eq!(
        fixture.repos.land(fixture.goal.clone()).await.unwrap(),
        Landed::Blocked {
            into: "main".into(),
            problem: CrewLandingProblem::Conflict,
            files: vec!["b.txt".into()],
        }
    );
}

#[tokio::test]
async fn landing_fast_forwards_and_never_touches_the_persons_changes() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    assert_eq!(
        fixture.repos.land(fixture.goal.clone()).await.unwrap(),
        Landed::Nothing {
            into: "main".into()
        }
    );
    commit(&placed.worktree, "a.txt", "landed\n");
    fixture.merge("taaaaa", &placed).await.unwrap();
    let standing = fixture
        .repos
        .standing(fixture.goal.clone())
        .await
        .unwrap()
        .unwrap();
    assert_eq!((standing.into.as_str(), standing.ahead), ("main", 2));
    let at = git(&fixture.repo, &["rev-parse", "cm/goal/oaaaaa"]);
    assert_eq!(standing.commit, at);

    // In the way: the person's change of the same file.
    write(&fixture.repo, "a.txt", "mine\n");
    let before = git(&fixture.repo, &["rev-parse", "main"]);
    assert_eq!(
        fixture.repos.land(fixture.goal.clone()).await.unwrap(),
        Landed::Blocked {
            into: "main".into(),
            problem: CrewLandingProblem::Dirty,
            files: vec!["a.txt".into()],
        }
    );
    assert_eq!(git(&fixture.repo, &["rev-parse", "main"]), before);
    assert_eq!(
        std::fs::read_to_string(fixture.repo.join("a.txt")).unwrap(),
        "mine\n"
    );
    git(&fixture.repo, &["checkout", "-q", "--", "a.txt"]);

    // On another branch.
    git(&fixture.repo, &["checkout", "-q", "-b", "topic"]);
    assert!(matches!(
        fixture.repos.land(fixture.goal.clone()).await.unwrap(),
        Landed::Blocked {
            problem: CrewLandingProblem::BranchChanged,
            ..
        }
    ));
    git(&fixture.repo, &["checkout", "-q", "main"]);

    // Changes elsewhere are no trouble and stay.
    write(&fixture.repo, "notes.txt", "mine\n");
    commit(&fixture.repo, "other.txt", "the person's\n");
    let landed = fixture.repos.land(fixture.goal.clone()).await.unwrap();
    let Landed::Done { into, commit: at } = landed else {
        panic!("{landed:?}");
    };
    assert_eq!(into, "main");
    assert_eq!(git(&fixture.repo, &["rev-parse", "main"]), at);
    assert_eq!(
        std::fs::read_to_string(fixture.repo.join("a.txt")).unwrap(),
        "landed\n"
    );
    assert!(fixture.repo.join("notes.txt").exists() && fixture.repo.join("other.txt").exists());
    assert!(
        !fixture
            .repo
            .join(".claude/worktrees/cm-goal-oaaaaa")
            .exists(),
        "the goal's worktree goes"
    );
    assert!(
        has_branch(&fixture.repo, "cm/goal/oaaaaa"),
        "its branch stays"
    );
    assert!(
        fixture
            .linux
            .argvs()
            .iter()
            .all(|argv| !argv.iter().any(|arg| arg == "push")),
        "nothing is ever pushed"
    );
    assert!(!fixture.repo.join("HOOK_RAN").exists());

    // The goal goes on: the next task starts from what landed.
    let placed = fixture.place("tbbbbb").await;
    assert!(placed.worktree.join("other.txt").exists());
}

#[tokio::test]
async fn cleaning_up_loses_nothing_that_is_not_committed() {
    let mut fixture = fixture();
    let kept = fixture.place("taaaaa").await;
    commit(&kept.worktree, "b.txt", "two\n");
    let cleaned = fixture
        .repos
        .clean(
            fixture.goal.clone(),
            task("taaaaa", Some(&kept)),
            Keeping::Branch,
        )
        .await
        .unwrap();
    assert_eq!(cleaned, Cleaned::GONE);
    assert!(!kept.worktree.exists());
    assert!(has_branch(&fixture.repo, "cm/front-end-taaaaa"));

    let discarded = fixture.place("tbbbbb").await;
    commit(&discarded.worktree, "c.txt", "three\n");
    fixture
        .repos
        .clean(
            fixture.goal.clone(),
            task("tbbbbb", Some(&discarded)),
            Keeping::Nothing,
        )
        .await
        .unwrap();
    assert!(!discarded.worktree.exists());
    assert!(!has_branch(&fixture.repo, "cm/front-end-tbbbbb"));

    let dirty = fixture.place("tccccc").await;
    write(&dirty.worktree, "precious.txt", "not committed\n");
    let cleaned = fixture
        .repos
        .clean(
            fixture.goal.clone(),
            task("tccccc", Some(&dirty)),
            Keeping::Nothing,
        )
        .await
        .unwrap();
    assert!(cleaned.is_gone && cleaned.kept.unwrap().contains("which stays"));
    assert!(!dirty.worktree.exists());
    let shown = git(&fixture.repo, &["show", "cm/front-end-tccccc:precious.txt"]);
    assert_eq!(shown, "not committed");
}

/// `git` of a member, which may fail.
fn tries(folder: &Path, args: &[&str]) -> bool {
    cm_platform::std_child_output(
        Command::new("git")
            .args(["-c", "user.name=T", "-c", "user.email=t@example.invalid"])
            .args(args)
            .current_dir(folder)
            .env("GIT_EDITOR", "true"),
    )
    .unwrap()
    .status
    .success()
}

#[tokio::test]
async fn work_that_is_not_on_the_tasks_branch_is_never_lost() {
    let mut fixture = fixture();
    // Committed on no branch.
    let detached = fixture.place("taaaaa").await;
    git(&detached.worktree, &["checkout", "-q", "--detach"]);
    let work = commit(&detached.worktree, "b.txt", "two\n");
    let refused = fixture.merge("taaaaa", &detached).await.unwrap_err();
    assert!(refused.contains("on no branch"), "{refused}");
    for keeping in [Keeping::Nothing, Keeping::Branch] {
        let refused = fixture
            .repos
            .clean(
                fixture.goal.clone(),
                task("taaaaa", Some(&detached)),
                keeping,
            )
            .await
            .unwrap_err();
        assert!(refused.contains("not on its own branch"), "{refused}");
    }
    assert!(detached.worktree.join("b.txt").exists());
    assert!(has_branch(&fixture.repo, "cm/front-end-taaaaa"));
    // It goes on where it was, and once its branch has the work it merges.
    let again = fixture
        .repos
        .place(fixture.goal.clone(), task("taaaaa", Some(&detached)))
        .await
        .unwrap();
    assert_eq!(git(&again.worktree, &["rev-parse", "HEAD"]), work);
    git(&detached.worktree, &["switch", "-q", "cm/front-end-taaaaa"]);
    git(&detached.worktree, &["merge", "-q", &work]);
    assert!(matches!(
        fixture.merge("taaaaa", &detached).await.unwrap(),
        Merged::Done { .. }
    ));

    // On a branch of its own choice.
    let switched = fixture.place("tbbbbb").await;
    git(&switched.worktree, &["switch", "-q", "-c", "feature"]);
    commit(&switched.worktree, "c.txt", "three\n");
    let refused = fixture.merge("tbbbbb", &switched).await.unwrap_err();
    assert!(refused.contains("on feature"), "{refused}");
    assert!(switched.worktree.join("c.txt").exists());

    // In the middle of a merge, with conflict markers in the files, or of a rebase.
    for how in ["merge", "rebase"] {
        let id = if how == "merge" { "tccccc" } else { "tddddd" };
        let placed = fixture.place(id).await;
        commit(&placed.worktree, "a.txt", how);
        commit(&fixture.repo, "a.txt", &format!("{how} main"));
        assert!(!tries(&placed.worktree, &[how, "main"]));
        let head = git(&placed.worktree, &["rev-parse", "HEAD"]);
        let refused = fixture.merge(id, &placed).await.unwrap_err();
        assert!(refused.contains("in the middle of"), "{refused}");
        assert!(
            fixture
                .repos
                .clean(
                    fixture.goal.clone(),
                    task(id, Some(&placed)),
                    Keeping::Nothing
                )
                .await
                .is_err()
        );
        assert_eq!(git(&placed.worktree, &["rev-parse", "HEAD"]), head);
        // All conflicts solved, yet not concluded.
        write(&placed.worktree, "a.txt", "solved\n");
        git(&placed.worktree, &["add", "a.txt"]);
        assert!(fixture.merge(id, &placed).await.is_err(), "{how}");
        let again = fixture
            .repos
            .place(fixture.goal.clone(), task(id, Some(&placed)))
            .await
            .unwrap();
        assert_eq!(again.worktree, placed.worktree);
        let end = if how == "merge" {
            "--continue"
        } else {
            "--abort"
        };
        assert!(tries(&placed.worktree, &[how, end]));
        assert!(matches!(
            fixture.merge(id, &placed).await.unwrap(),
            Merged::Done { .. }
        ));
    }
}

#[tokio::test]
async fn secrets_are_never_committed_for_a_member() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    write(&placed.worktree, "work.txt", "half\n");
    write(&placed.worktree, ".env", "A=1\n");
    write(&placed.worktree, ".env.example", "A=\n");
    write(
        &placed.worktree,
        "notes [1].md",
        "password = hunter2hunter2hunter2\n",
    );
    let Merged::Done { cleaned, .. } = fixture.merge("taaaaa", &placed).await.unwrap() else {
        panic!("it merges");
    };
    assert!(!cleaned.is_gone);
    let kept = cleaned.kept.unwrap();
    assert!(kept.contains(".env, notes [1].md"), "{kept}");
    let worktree = fixture.repo.join(".claude/worktrees/cm-goal-oaaaaa");
    assert!(worktree.join("work.txt").exists() && worktree.join(".env.example").exists());
    assert!(!worktree.join(".env").exists() && !worktree.join("notes [1].md").exists());
    let files = git(&fixture.repo, &["log", "--all", "--name-only", "--format="]);
    assert!(!files.contains("notes") && !files.lines().any(|file| file == ".env"));
    assert!(placed.worktree.join(".env").exists(), "they stay there");
}

#[tokio::test]
async fn only_a_worktree_that_was_never_finished_is_made_again() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    let path = placed.worktree.to_str().unwrap().to_owned();
    let place = async |fixture: &Fixture| {
        fixture
            .repos
            .place(fixture.goal.clone(), task("taaaaa", Some(&placed)))
            .await
    };
    git(
        &fixture.repo,
        &["worktree", "lock", "--reason", "mine", &path],
    );
    assert!(place(&fixture).await.unwrap_err().contains("locked"));
    git(&fixture.repo, &["worktree", "unlock", &path]);
    let lock = ["worktree", "lock", "--reason", "initializing", &path];
    git(&fixture.repo, &lock);
    write(&placed.worktree, "new.txt", "work\n");
    let refused = place(&fixture).await.unwrap_err();
    assert!(refused.contains("yet holds changes"), "{refused}");
    assert!(placed.worktree.join("new.txt").exists());
    std::fs::remove_file(placed.worktree.join("new.txt")).unwrap();
    std::fs::remove_file(placed.worktree.join("a.txt")).unwrap();
    place(&fixture).await.unwrap();
    assert!(placed.worktree.join("a.txt").exists(), "made again");
}

#[tokio::test]
async fn only_what_the_daemon_made_is_removed() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    let site = fixture.repos.site(&fixture.goal).await.unwrap();
    for path in [
        fixture.repo.clone(),
        fixture.repo.join(".claude/worktrees/mine"),
        fixture.repo.join(".claude/worktrees/cm-x/../../.."),
        PathBuf::from("/tmp/cm-x"),
    ] {
        assert!(
            fixture.repos.remove_worktree(&site, &path).await.is_err(),
            "{path:?}"
        );
    }
    // A branch that is not the daemon's is never deleted, whatever the record says.
    git(&fixture.repo, &["branch", "topic"]);
    let mut other = task("taaaaa", Some(&placed));
    other.branch = Some("topic".into());
    fixture
        .repos
        .clean(fixture.goal.clone(), other, Keeping::Nothing)
        .await
        .unwrap();
    assert!(has_branch(&fixture.repo, "topic"));
    for branch in ["-x", "cm/-x..y", "cm/a b", "main"] {
        assert!(!super::is_our_branch(branch), "{branch}");
    }
}

#[tokio::test]
async fn a_project_without_an_account_that_may_write_says_so() {
    let mut fixture = fixture();
    fixture.goal.accounts = vec![InstanceId::generate()];
    let problem = fixture
        .repos
        .place(fixture.goal.clone(), task("taaaaa", None))
        .await
        .unwrap_err();
    assert!(problem.contains("no account of the project"), "{problem}");
    let mut outside = self::fixture();
    outside.goal.folder = "/etc".into();
    assert!(
        outside
            .repos
            .place(outside.goal.clone(), task("taaaaa", None))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_converted_goals_checks_worktree_is_put_on_its_branch() {
    let mut fixture = fixture();
    git(&fixture.repo, &["branch", "cm/goal/oaaaaa"]);
    std::fs::create_dir_all(fixture.repo.join(".claude/worktrees")).unwrap();
    git(
        &fixture.repo,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            ".claude/worktrees/cm-goal-oaaaaa",
            "main",
        ],
    );
    fixture.goal.placed.branch = Some("cm/goal/oaaaaa".into());
    fixture.goal.placed.work_branch = Some("main".into());
    let placed = fixture.place("taaaaa").await;
    commit(&placed.worktree, "b.txt", "two\n");
    assert!(matches!(
        fixture.merge("taaaaa", &placed).await.unwrap(),
        Merged::Done { .. }
    ));
}
