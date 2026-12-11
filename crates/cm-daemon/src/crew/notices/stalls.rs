//! A task that goes on without getting anywhere (〈系統主動提醒〉 5): turns in a row that changed
//! no file, made no commit and reported nothing tell 駕駛員 once a stall, which wakes it, beside
//! the news of a member that fell silent. Whether a file changed or a commit was made is read
//! from git as a mark of the task's worktree. Turns that end while all work is paused do not
//! count; the count lives while the daemon does.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::crew::Crew;
use crate::crew::git::TaskGit;
use crate::crew::news::News;

/// Turns in a row that get nowhere before 駕駛員 hears of it.
pub(in crate::crew) const STALLED_TURNS: u32 = 3;
/// Most tasks counted at once; closed tasks' counts are dropped all together past it.
const MAX_COUNTED: usize = 2_000;

/// What a turn that goes on working came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::crew) enum Turned {
    /// It reported in it.
    Reported,
    /// It went on: whether it got anywhere is in its worktree.
    Went,
}

#[derive(Default)]
pub(in crate::crew) struct Stalls {
    tasks: Mutex<HashMap<String, Stall>>,
}

impl Stalls {
    fn tasks(&self) -> MutexGuard<'_, HashMap<String, Stall>> {
        self.tasks.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One task's count.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Stall {
    /// Turns given out, in the order they ended; a turn read after a later one is dropped.
    given: u64,
    taken: u64,
    /// Its worktree as the last turn left it; `None` before the first.
    mark: Option<String>,
    /// Turns in a row that got nowhere.
    idle: u32,
    is_told: bool,
}

impl Stall {
    /// Counts a turn whose worktree reads `mark` (`None`: it cannot be read); whether 駕駛員
    /// is to hear of it now.
    pub(super) fn count(&mut self, turned: Turned, mark: Option<String>) -> bool {
        let is_moved = match (&self.mark, &mark) {
            (Some(before), Some(now)) => before != now,
            _ => false,
        };
        // The first mark is where it starts from: what that turn did is not known.
        let is_first = self.mark.is_none() && mark.is_some();
        if mark.is_some() {
            self.mark = mark;
        }
        if is_first && turned == Turned::Went {
            return false;
        }
        if turned == Turned::Reported || is_moved {
            self.idle = 0;
            self.is_told = false;
            return false;
        }
        self.idle = self.idle.saturating_add(1);
        if self.idle >= STALLED_TURNS && !self.is_told {
            self.is_told = true;
            return true;
        }
        false
    }
}

impl Crew {
    /// A turn ended; `None` when the task does not go on working, which ends no count.
    pub(in crate::crew) fn notice_turn(&self, id: &str, turned: Option<Turned>) {
        let Some(turned) = turned else {
            return;
        };
        let found = {
            let state = self.state();
            if state.paused.is_some() {
                return;
            }
            state.tasks.get(id).cloned()
        };
        let Some(task) = found else {
            return;
        };
        let turn = {
            let mut tasks = self.stalls.tasks();
            if tasks.len() >= MAX_COUNTED && !tasks.contains_key(id) {
                tasks.clear();
            }
            let stall = tasks.entry(id.to_owned()).or_default();
            stall.given += 1;
            stall.given
        };
        self.in_background(move |crew| async move {
            let mark = match crew.goal_git(&task.goal) {
                Ok(goal) if task.worktree.is_some() => crew
                    .repos
                    .mark(goal, TaskGit::of(&task))
                    .await
                    .ok()
                    .flatten(),
                _ => None,
            };
            let tells = {
                let mut tasks = crew.stalls.tasks();
                let Some(stall) = tasks.get_mut(&task.id) else {
                    return;
                };
                if turn <= stall.taken {
                    return;
                }
                stall.taken = turn;
                stall.count(turned, mark)
            };
            if tells {
                crew.tell_stalled(&task.id).await;
            }
        });
    }

    /// Turns in a row the task got nowhere, while it is counted.
    #[cfg(test)]
    pub(super) fn idle_turns(&self, id: &str) -> Option<u32> {
        self.stalls.tasks().get(id).map(|stall| stall.idle)
    }

    /// 駕駛員 hears that the task got nowhere for a while, once; it wakes.
    async fn tell_stalled(&self, id: &str) {
        let found = {
            let state = self.state();
            state.tasks.get(id).map(|task| {
                let news = News::NoProgress {
                    task: task.id.clone(),
                    title: task.title.clone(),
                    member: task.member_name.clone(),
                    turns: STALLED_TURNS,
                    last_tool: task.live.last_tool.as_ref().map(|call| call.text.clone()),
                };
                (task.goal.clone(), news)
            })
        };
        if let Some((goal, news)) = found {
            self.tell(&goal, news, true).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn mark(text: &str) -> Option<String> {
        Some(text.to_owned())
    }

    #[test]
    fn three_turns_that_get_nowhere_tell_once() {
        let mut stall = Stall::default();
        assert!(!stall.count(Turned::Went, mark("a")), "where it starts");
        assert!(!stall.count(Turned::Went, mark("a")));
        assert!(!stall.count(Turned::Went, mark("a")));
        assert!(stall.count(Turned::Went, mark("a")), "the third in a row");
        assert!(!stall.count(Turned::Went, mark("a")), "once a stall");
        assert!(!stall.count(Turned::Went, None));
    }

    #[test]
    fn a_change_a_commit_or_a_report_starts_the_count_again() {
        let mut stall = Stall::default();
        stall.count(Turned::Went, mark("a"));
        stall.count(Turned::Went, mark("a"));
        stall.count(Turned::Went, mark("a"));
        assert!(
            !stall.count(Turned::Went, mark("b")),
            "a file changed or a commit"
        );
        assert_eq!(stall.idle, 0);
        stall.count(Turned::Went, mark("b"));
        stall.count(Turned::Went, mark("b"));
        assert!(!stall.count(Turned::Reported, mark("b")), "a report");
        stall.count(Turned::Went, mark("b"));
        stall.count(Turned::Went, mark("b"));
        assert!(
            stall.count(Turned::Went, mark("b")),
            "a new stall is told again"
        );
    }

    #[test]
    fn a_worktree_git_cannot_read_counts_as_unchanged() {
        let mut stall = Stall::default();
        for _ in 0..2 {
            assert!(!stall.count(Turned::Went, None));
        }
        assert!(stall.count(Turned::Went, None));
    }
}
