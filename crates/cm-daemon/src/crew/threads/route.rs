//! Who a post is for (〈貼文種類與收件人〉): the one named, or the owners of its paths. Owners are
//! the goal's other open tasks whose declared scope, claims or changed files match; the best is
//! the longest match, a working one first. Variants of one work, a fork and its origin, reviews
//! and monitored organisation accounts are never routed to by paths.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cm_proto::{ApiError, CrewTaskState, TeamMemberRef};
use cm_store::CrewPathKind;
use tokio::time::Instant;

use crate::crew::board::Task;
use crate::crew::directory::validate::invalid;
use crate::crew::git::TaskGit;
use crate::crew::scope::overlaps::is_one_work;
use crate::crew::scope::paths::{self, is_within};
use crate::crew::{Crew, State};

/// How long files read from a worktree stand for it.
const CHANGED_FRESH: Duration = Duration::from_secs(60);
/// The longest a read of a worktree's files may take while a post waits.
const CHANGED_READ: Duration = Duration::from_secs(15);
const MAX_PATH_BYTES: usize = 1024;

/// A post's paths as kept, and why the others were not.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Paths {
    /// Relative to the repository.
    pub(super) kept: Vec<String>,
    /// Those that find owners: not a folder right under the repository.
    pub(super) routed: Vec<String>,
    /// English lines for the poster.
    pub(super) notes: Vec<String>,
}

/// Paths as said: relative, or in full under the goal's folder, its repository or the poster's
/// worktree. `repository` is where the goal's repository is on this computer, to tell a folder
/// right under it from a file.
pub(super) fn normal(said: &[String], roots: &[String], repository: Option<&Path>) -> Paths {
    let mut paths = Paths::default();
    for path in said.iter().take(cm_proto::MAX_CREW_POST_PATHS) {
        let path = path.trim();
        if path.is_empty() {
            continue;
        }
        if path.len() > MAX_PATH_BYTES {
            paths
                .notes
                .push("a path longer than 1024 bytes was left out".to_owned());
            continue;
        }
        match paths::prefix(path, roots) {
            Ok(kept) => {
                if paths.kept.contains(&kept) {
                    continue;
                }
                if is_top_folder(&kept, repository) {
                    paths.notes.push(format!(
                        "`{kept}` is a whole top folder: too wide to find who works on it; name \
                         deeper paths"
                    ));
                } else {
                    paths.routed.push(kept.clone());
                }
                paths.kept.push(kept);
            }
            Err(why) => {
                let shown = crate::team::stream::clean(path, 120);
                let why = if path.starts_with('/') || path.contains(":\\") {
                    "it is outside the goal's repository"
                } else {
                    why
                };
                paths.notes.push(format!("`{shown}` was left out: {why}"));
            }
        }
    }
    if said.len() > cm_proto::MAX_CREW_POST_PATHS {
        paths.notes.push(format!(
            "only the first {} paths were taken",
            cm_proto::MAX_CREW_POST_PATHS
        ));
    }
    paths
}

/// A single part that is a folder: on this computer when it can tell, else a name without a dot.
fn is_top_folder(path: &str, repository: Option<&Path>) -> bool {
    if path.contains('/') {
        return false;
    }
    match repository.map(|root| root.join(path)) {
        Some(full) if full.exists() => full.is_dir(),
        _ => !path.contains('.'),
    }
}

/// The tasks whose accounts no organisation monitors: what crosses into those only does when
/// named (〈安全〉).
pub(super) fn unmonitored(
    tasks: Vec<&Task>,
    is_monitored: impl Fn(&TeamMemberRef) -> bool,
) -> Vec<Task> {
    tasks
        .into_iter()
        .filter(|task| !is_monitored(&task.worker))
        .cloned()
        .collect()
}

/// How well one task's paths match a post's: the longest path both share, `0` for none.
pub(super) fn matched(post: &[String], its: &[String]) -> usize {
    post.iter()
        .flat_map(|one| {
            its.iter()
                .filter(move |other| is_within(one, other) || is_within(other, one))
                .map(move |other| one.len().min(other.len()))
        })
        .max()
        .unwrap_or(0)
}

/// A task that may own paths, with them.
#[derive(Debug, Clone)]
pub(super) struct Candidate {
    pub(super) task: String,
    pub(super) is_working: bool,
    pub(super) seq: i64,
    pub(super) paths: Vec<String>,
}

/// The owners of `post`'s paths, the best first: the longest match, then working, then oldest.
pub(super) fn owners(post: &[String], candidates: &[Candidate]) -> Vec<String> {
    let mut found: Vec<(usize, &Candidate)> = candidates
        .iter()
        .map(|candidate| (matched(post, &candidate.paths), candidate))
        .filter(|(score, _)| *score > 0)
        .collect();
    found.sort_by(|(left, one), (right, other)| {
        right
            .cmp(left)
            .then(other.is_working.cmp(&one.is_working))
            .then(one.seq.cmp(&other.seq))
    });
    found
        .into_iter()
        .map(|(_, candidate)| candidate.task.clone())
        .collect()
}

impl State {
    /// The goal's tasks that may be routed to by paths, without their claims and files yet;
    /// `author` is left out with its variants and forks.
    pub(super) fn may_own(&self, goal: &str, author: Option<&Task>) -> Vec<&Task> {
        self.tasks
            .values()
            .filter(|task| {
                task.goal == goal
                    && task.state != CrewTaskState::Closed
                    && task.review.is_none()
                    && !task.is_read_only
                    && author
                        .is_none_or(|author| author.id != task.id && !is_one_work(author, task))
            })
            .collect()
    }
}

impl Crew {
    /// Whether the account is monitored by an organisation: then nothing is routed to it by
    /// paths, only by name (〈安全〉).
    pub(in crate::crew) fn is_monitored(&self, worker: &TeamMemberRef) -> bool {
        match worker {
            TeamMemberRef::Account(account) => self.linux.is_monitored(*account),
            TeamMemberRef::Agent(_) => false,
        }
    }

    /// The owners of the paths among the goal's tasks, the best first.
    pub(super) async fn find_owners(
        self: &Arc<Self>,
        goal: &str,
        author: Option<&str>,
        routed: &[String],
    ) -> Vec<String> {
        if routed.is_empty() {
            return Vec::new();
        }
        let tasks: Vec<Task> = {
            let state = self.state();
            let author = author.and_then(|id| state.tasks.get(id));
            unmonitored(state.may_own(goal, author), |worker| {
                self.is_monitored(worker)
            })
        };
        // Each worktree is read at once, not one after another.
        let reads = tasks.iter().map(|task| self.paths_of(task));
        let candidates: Vec<Candidate> = futures::future::join_all(reads).await;
        owners(routed, &candidates)
    }

    /// What a task works on: its declared scope, its claims and the files it changed, without
    /// the files that never count.
    async fn paths_of(&self, task: &Task) -> Candidate {
        let mut paths = task.scope.clone();
        let wanted = task.id.clone();
        let claimed = self
            .store
            .call(move |store| store.crew_task_paths_of(&wanted, CrewPathKind::Claimed))
            .await
            .unwrap_or_default();
        paths.extend(claimed);
        paths.extend(self.changed_now(&task.id).await.unwrap_or_default());
        let ignored = self.ignored_in(&task.project);
        paths.retain(|path| !ignored.is_ignored(path));
        Candidate {
            task: task.id.clone(),
            is_working: task.state == CrewTaskState::Working,
            seq: task.seq,
            paths,
        }
    }

    /// The files the task changed: read from its worktree now (at most once a minute), else as
    /// last recorded. `None` for a task the crew does not hold.
    pub(in crate::crew) async fn changed_now(&self, task: &str) -> Option<Vec<String>> {
        let found = self.state().tasks.get(task).cloned()?;
        if let Some((at, files)) = self.state().board.changed.get(task)
            && at.elapsed() < CHANGED_FRESH
        {
            return Some(files.clone());
        }
        let has_own = found.workspace == cm_proto::CrewWorkspace::Own
            && found.branch.is_some()
            && found.base.is_some()
            && found.worktree.is_some();
        let read = match self.goal_git(&found.goal) {
            Ok(goal) if has_own => {
                let files = self.repos.files(goal, TaskGit::of(&found));
                tokio::time::timeout(CHANGED_READ, files).await.ok()
            }
            _ => None,
        };
        let files = match read {
            Some(Ok(files)) => {
                let mut named: Vec<String> = files
                    .iter()
                    .flat_map(|file| paths::named(&file.path))
                    .collect();
                named.sort();
                named.dedup();
                named
            }
            _ => {
                let wanted = task.to_owned();
                self.store
                    .call(move |store| store.crew_task_paths(&wanted))
                    .await
                    .unwrap_or_default()
            }
        };
        let mut state = self.state();
        if state.tasks.contains_key(task) {
            state
                .board
                .changed
                .insert(task.to_owned(), (Instant::now(), files.clone()));
        }
        Some(files)
    }

    /// One task of the goal as `to` names it: its id, or a card's name when exactly one open
    /// task of the goal has that card.
    pub(super) fn named_task(&self, goal: &str, said: &str) -> Result<String, ApiError> {
        let said = said.trim();
        let state = self.state();
        if let Some(task) = state.tasks.get(said)
            && task.goal == goal
        {
            return Ok(task.id.clone());
        }
        let named: Vec<&Task> = state
            .tasks
            .values()
            .filter(|task| {
                task.goal == goal
                    && task.state != CrewTaskState::Closed
                    && crate::crew::directory::validate::is_same_name(&task.member_name, said)
            })
            .collect();
        match named.as_slice() {
            [one] => Ok(one.id.clone()),
            [] => Err(invalid(
                "to",
                "unknown",
                format!(
                    "no open task of this goal is `{}`: name tasks by id (board op peers \
                     lists them)",
                    crate::team::stream::clean(said, 40)
                ),
            )),
            _ => Err(invalid(
                "to",
                "ambiguous",
                "several open tasks have that card: name the task by its id",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn candidate(task: &str, is_working: bool, seq: i64, paths: &[&str]) -> Candidate {
        Candidate {
            task: task.into(),
            is_working,
            seq,
            paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        }
    }

    #[test]
    fn the_best_owner_has_the_longest_match_then_works_then_came_first() {
        let candidates = [
            candidate("ta", true, 1, &["src/api"]),
            candidate("tb", false, 2, &["src/api/user.rs"]),
            candidate("tc", false, 3, &["docs"]),
            candidate("td", true, 4, &["src/api/user.rs"]),
        ];
        let post = vec!["src/api/user.rs".to_owned()];
        assert_eq!(owners(&post, &candidates), ["td", "tb", "ta"]);
        let wide = vec!["src/api".to_owned()];
        assert_eq!(owners(&wide, &candidates), ["ta", "td", "tb"]);
        assert!(owners(&["web".to_owned()], &candidates).is_empty());
    }

    #[test]
    fn monitored_accounts_are_never_found_by_paths() {
        let monitored = cm_model::InstanceId::generate();
        let mut seat = crate::crew::board::record::tests::task("tseat");
        seat.worker = TeamMemberRef::Account(monitored);
        let mut own = crate::crew::board::record::tests::task("town");
        own.worker = TeamMemberRef::Account(cm_model::InstanceId::generate());
        let agent = crate::crew::board::record::tests::task("tagnt");
        let kept = unmonitored(vec![&seat, &own, &agent], |worker| {
            *worker == TeamMemberRef::Account(monitored)
        });
        let ids: Vec<&str> = kept.iter().map(|task| task.id.as_str()).collect();
        assert_eq!(ids, ["town", "tagnt"]);
    }

    #[test]
    fn paths_are_made_relative_and_a_top_folder_finds_nobody() {
        let roots = vec![
            "/repo".to_owned(),
            "/repo/.claude/worktrees/cm-x-tabc".to_owned(),
        ];
        let said = vec![
            "src/api.rs".to_owned(),
            "/repo/.claude/worktrees/cm-x-tabc/src/db.rs".to_owned(),
            "/repo/web/app.tsx".to_owned(),
            "/elsewhere/x.rs".to_owned(),
            "../up.rs".to_owned(),
            "src".to_owned(),
            "Cargo.toml".to_owned(),
            "src/api.rs".to_owned(),
        ];
        let paths = normal(&said, &roots, None);
        assert_eq!(
            paths.kept,
            [
                "src/api.rs",
                "src/db.rs",
                "web/app.tsx",
                "src",
                "Cargo.toml"
            ]
        );
        assert_eq!(
            paths.routed,
            ["src/api.rs", "src/db.rs", "web/app.tsx", "Cargo.toml"]
        );
        assert_eq!(paths.notes.len(), 3, "{:?}", paths.notes);
        assert!(paths.notes[0].contains("outside the goal's repository"));
        assert!(paths.notes[2].contains("too wide"));
    }
}
