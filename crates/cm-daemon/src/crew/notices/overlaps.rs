//! Tasks of a goal that change the same files (〈系統主動提醒〉 2): what `start` declared, what
//! they claimed on the board, what they changed. Both hear it once per pair, ever, and 駕駛員
//! gets a line; who does what stays 駕駛員's, so nothing opens a talk between them. Reviews do
//! not count, nor the variants of one work or a fork and its origin. A task of an account an
//! organization monitors is not told by itself; the other side and 駕駛員 still are.

use std::collections::BTreeSet;

use cm_proto::{CrewBoardFact, CrewTaskState, TeamMemberRef};

use super::{POSTING, fact, words};
use crate::crew::Crew;
use crate::crew::board::Task;
use crate::crew::scope::overlaps::is_one_work;
use crate::crew::scope::paths::is_within;
use crate::crew::threads::SystemPost;

/// A task as the state holds it, for its side of a pair.
struct Found {
    id: String,
    seq: i64,
    title: String,
    declared: Vec<String>,
    worker: TeamMemberRef,
}

impl Found {
    fn of(task: &Task) -> Self {
        Self {
            id: task.id.clone(),
            seq: task.seq,
            title: task.title.clone(),
            declared: task.scope.clone(),
            worker: task.worker.clone(),
        }
    }
}

/// A task of the pair as the notice names it.
struct Side {
    id: String,
    seq: i64,
    title: String,
    /// What `start` declared and what it claimed.
    scope: Vec<String>,
    /// That, and what it changed.
    covers: BTreeSet<String>,
    /// Its account is monitored by an organization: nothing reaches it by itself.
    is_monitored: bool,
}

/// What both cover: where a path of one lies in a path of the other, the deeper one, then the
/// widest of those that lie in each other.
pub(super) fn shared(one: &BTreeSet<String>, other: &BTreeSet<String>) -> Vec<String> {
    let mut found = BTreeSet::new();
    for left in one {
        for right in other {
            if is_within(left, right) {
                found.insert(left.clone());
            } else if is_within(right, left) {
                found.insert(right.clone());
            }
        }
    }
    found
        .iter()
        .filter(|path| {
            !found
                .iter()
                .any(|wider| wider != *path && is_within(path, wider))
        })
        .cloned()
        .collect()
}

impl Crew {
    /// What `task` changed or claimed was recorded: the tasks of its goal it overlaps are told,
    /// in the background.
    pub(in crate::crew) fn notice_overlaps(&self, task: &str) {
        let task = task.to_owned();
        self.in_background(|crew| async move {
            let posts = crew.plan_overlaps(&task).await;
            let _posting = POSTING.lock().await;
            crew.post_notices(posts).await;
        });
    }

    /// The pairs of `id` and another open task of its goal that cover the same paths.
    pub(super) async fn plan_overlaps(&self, id: &str) -> Vec<SystemPost> {
        let found = {
            let state = self.state();
            state
                .tasks
                .get(id)
                .filter(|task| is_counted(task))
                .map(|task| {
                    let others: Vec<Found> = state
                        .tasks
                        .values()
                        .filter(|other| {
                            other.goal == task.goal
                                && other.id != task.id
                                && is_counted(other)
                                && !is_one_work(task, other)
                        })
                        .map(Found::of)
                        .collect();
                    (
                        task.goal.clone(),
                        task.project.clone(),
                        Found::of(task),
                        others,
                    )
                })
        };
        let Some((goal, project, me, mut others)) = found else {
            return Vec::new();
        };
        others.sort_by_key(|other| other.seq);
        if others.is_empty() || self.is_board_off(&project) {
            return Vec::new();
        }
        let ignored = self.ignored_in(&project);
        let ids: Vec<String> = std::iter::once(&me)
            .chain(&others)
            .map(|found| found.id.clone())
            .collect();
        let mut kept = self.kept_paths(ids).await;
        let mut side = |found: Found| {
            let paths = kept.remove(&found.id).unwrap_or_default();
            let scope: Vec<String> = found
                .declared
                .into_iter()
                .chain(paths.claimed)
                .collect::<BTreeSet<String>>()
                .into_iter()
                .filter(|path| !ignored.is_ignored(path))
                .collect();
            let covers = scope.iter().cloned().chain(paths.changed);
            Side {
                covers: ignored.counted(covers),
                is_monitored: self.is_monitored(&found.worker),
                id: found.id,
                seq: found.seq,
                title: found.title,
                scope,
            }
        };
        let me = side(me);
        let others: Vec<Side> = others.into_iter().map(&mut side).collect();
        others
            .iter()
            .filter_map(|other| {
                let paths = shared(&me.covers, &other.covers);
                (!paths.is_empty()).then(|| pair(&goal, &me, other, paths))
            })
            .collect()
    }
}

/// Whether the task's paths count: it is open and reviews nothing.
fn is_counted(task: &Task) -> bool {
    task.state != CrewTaskState::Closed && task.review.is_none()
}

/// The notice of a pair: to both, the older first, but a side of a monitored account.
fn pair(goal: &str, one: &Side, other: &Side, paths: Vec<String>) -> SystemPost {
    let (older, newer) = if (one.seq, &one.id) <= (other.seq, &other.id) {
        (one, other)
    } else {
        (other, one)
    };
    let (first, second) = (
        words::task(&older.id, &older.title),
        words::task(&newer.id, &newer.title),
    );
    SystemPost {
        goal: goal.to_owned(),
        to: [older, newer]
            .iter()
            .filter(|side| !side.is_monitored)
            .map(|side| side.id.clone())
            .collect(),
        text: words::overlap(
            (&first, &older.id, &older.scope),
            (&second, &newer.id, &newer.scope),
            &paths,
        ),
        for_lead: Some(words::lead_overlap(&first, &second, &paths)),
        paths,
        fact: fact(
            CrewBoardFact::Overlap,
            Some(older.id.as_str()),
            &older.title,
        ),
        once: Some(format!("overlap:{}:{}", older.id, newer.id)),
        thread: None,
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn set(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|path| (*path).to_owned()).collect()
    }

    #[test]
    fn what_both_cover_is_the_narrower_of_each_pair() {
        assert_eq!(
            shared(&set(&["src/api"]), &set(&["src/api/users.rs", "docs"])),
            ["src/api/users.rs"]
        );
        assert_eq!(
            shared(&set(&["src"]), &set(&["src/api/a.rs", "src/ui/b.rs"])),
            ["src/api/a.rs", "src/ui/b.rs"]
        );
        assert!(shared(&set(&["src/api"]), &set(&["src/apis", "src/ui"])).is_empty());
        assert!(shared(&set(&[]), &set(&["src"])).is_empty());
    }

    #[test]
    fn what_lies_in_another_shared_path_is_said_once() {
        let one = set(&["src/api", "src/api/a.rs"]);
        let other = set(&["src/api", "src/api/a.rs"]);
        assert_eq!(shared(&one, &other), ["src/api"]);
    }
}
