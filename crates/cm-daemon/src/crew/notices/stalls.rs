//! A task that goes on without getting anywhere (〈系統主動提醒〉 5): working turns in a row that
//! changed no file, made no commit, reported nothing and posted nothing on the board tell
//! 駕駛員 once a stall, which wakes it, beside the news of a member that fell silent. Whether a
//! file changed or a commit was made is read from git as a mark of the task's worktree, taken
//! when a run starts and after each turn. Reviews and verifications change nothing by design
//! and are not counted; turns that end while all work is paused, or that git cannot read, do
//! not count. The count lives while the daemon does, and starts again for another member.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_proto::CrewTaskState;
use jiff::Timestamp;

use crate::crew::Crew;
use crate::crew::board::Task;
use crate::crew::git::TaskGit;
use crate::crew::news::News;

/// Turns in a row that get nowhere before 駕駛員 hears of it.
pub(in crate::crew) const STALLED_TURNS: u32 = 3;
/// Most tasks counted at once; past it the one counted longest ago goes.
const MAX_COUNTED: usize = 2_000;

/// What a working turn came to, besides its worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::crew) enum Turned {
    /// It reported in it.
    Reported,
    /// It went on: whether it got anywhere is in its worktree and on the board.
    Went,
}

/// Where its worktree stood, as git read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Seen {
    /// Git could not say now, as when its Linux is not up: the turn is not counted.
    Unread,
    /// It works in the goal's worktree: only reports and posts count.
    Shared,
    Mark(String),
}

#[derive(Default)]
pub(in crate::crew) struct Stalls {
    tasks: Mutex<HashMap<String, Stall>>,
    /// Counts up: which task was counted longest ago.
    next: Mutex<u64>,
}

impl Stalls {
    fn tasks(&self) -> MutexGuard<'_, HashMap<String, Stall>> {
        self.tasks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn touch(&self) -> u64 {
        let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
        *next += 1;
        *next
    }

    /// The task's count, made anew for another card; the number of its next turn. Past
    /// [`MAX_COUNTED`] tasks, the one counted longest ago goes.
    fn turn_of(&self, id: &str, member: Option<&String>) -> u64 {
        let touched = self.touch();
        let mut tasks = self.tasks();
        if tasks.len() >= MAX_COUNTED && !tasks.contains_key(id) {
            let oldest = tasks
                .iter()
                .min_by_key(|(_, stall)| stall.touched)
                .map(|(id, _)| id.clone());
            if let Some(oldest) = oldest {
                tasks.remove(&oldest);
            }
        }
        let stall = tasks.entry(id.to_owned()).or_default();
        if stall.member.as_ref() != member {
            *stall = Stall {
                member: member.cloned(),
                ..Stall::default()
            };
        }
        stall.touched = touched;
        stall.given += 1;
        stall.given
    }
}

/// One task's count.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Stall {
    /// The card whose runs it counts.
    member: Option<String>,
    /// Turns given out, in the order they ended; a turn read after a later one is dropped.
    given: u64,
    taken: u64,
    /// Its worktree as the last turn, or its run's start, left it.
    mark: Option<String>,
    /// Turns in a row that got nowhere.
    idle: u32,
    is_told: bool,
    /// When its last counted turn ended: posts after it are the next turn's.
    since: Option<Timestamp>,
    touched: u64,
}

impl Stall {
    /// Counts a working turn; whether 駕駛員 is to hear of it now.
    pub(super) fn count(&mut self, turned: Turned, seen: Seen) -> bool {
        let (is_moved, is_first) = match seen {
            Seen::Unread if turned == Turned::Went => return false,
            Seen::Unread | Seen::Shared => (false, false),
            Seen::Mark(mark) => {
                let is_moved = self.mark.as_ref().is_some_and(|before| *before != mark);
                // Without a mark of where it started, what the first turn did is not known.
                let is_first = self.mark.is_none();
                self.mark = Some(mark);
                (is_moved, is_first)
            }
        };
        if turned == Turned::Reported || is_moved {
            self.idle = 0;
            self.is_told = false;
            return false;
        }
        if is_first {
            return false;
        }
        self.idle = self.idle.saturating_add(1);
        if self.idle >= STALLED_TURNS && !self.is_told {
            self.is_told = true;
            return true;
        }
        false
    }

    /// Where its run starts, unless a turn said so already.
    fn started_at(&mut self, mark: String) {
        if self.mark.is_none() && self.taken == 0 {
            self.mark = Some(mark);
        }
    }
}

/// Whether the task is counted: reviews and verifications change nothing by design.
fn is_counted(task: &Task) -> bool {
    task.review.is_none()
}

impl Crew {
    /// A run of the task starts: where its worktree stands is where its turns start from.
    pub(in crate::crew) fn notice_start(&self, id: &str) {
        let Some(task) = self.counted_task(id) else {
            return;
        };
        self.stall_of(&task);
        self.in_background(move |crew| async move {
            let Seen::Mark(mark) = crew.seen(&task).await else {
                return;
            };
            if let Some(stall) = crew.stalls.tasks().get_mut(&task.id) {
                stall.started_at(mark);
            }
        });
    }

    /// A turn ended; `None` when the task does not go on working, which counts nothing.
    pub(in crate::crew) fn notice_turn(&self, id: &str, turned: Option<Turned>) {
        let Some(turned) = turned else {
            return;
        };
        let Some(task) = self.counted_task(id) else {
            return;
        };
        let now = Timestamp::now();
        let (turn, since) = {
            let given = self.stall_of(&task);
            let mut tasks = self.stalls.tasks();
            let Some(stall) = tasks.get_mut(id) else {
                return;
            };
            let since = stall.since.replace(now).or(task.started_at);
            (given, since)
        };
        self.in_background(move |crew| async move {
            let seen = crew.seen(&task).await;
            let has_posted = match since {
                Some(since) => crew.posted_since(&task.id, since).await,
                None => false,
            };
            let turned = if has_posted { Turned::Reported } else { turned };
            let tells = {
                let mut tasks = crew.stalls.tasks();
                let Some(stall) = tasks.get_mut(&task.id) else {
                    return;
                };
                if turn <= stall.taken {
                    return;
                }
                stall.taken = turn;
                stall.count(turned, seen)
            };
            if tells {
                crew.tell_stalled(&task.id).await;
            }
        });
    }

    /// The task starts over with another member, or anew: what it did before is not counted.
    pub(in crate::crew) fn forget_stall(&self, id: &str) {
        self.stalls.tasks().remove(id);
    }

    /// The task as the state holds it, while it works, nothing is paused and it is counted.
    fn counted_task(&self, id: &str) -> Option<Task> {
        let state = self.state();
        if state.paused.is_some() {
            return None;
        }
        state
            .tasks
            .get(id)
            .filter(|task| task.state == CrewTaskState::Working && is_counted(task))
            .cloned()
    }

    /// Its count, made for its card anew when the card changed; the number of its next turn.
    fn stall_of(&self, task: &Task) -> u64 {
        self.stalls.turn_of(&task.id, task.member.as_ref())
    }

    /// Where its worktree stands now.
    async fn seen(&self, task: &Task) -> Seen {
        let has_own = task.workspace == cm_proto::CrewWorkspace::Own
            && task.branch.is_some()
            && task.worktree.is_some();
        if !has_own {
            return Seen::Shared;
        }
        let Ok(goal) = self.goal_git(&task.goal) else {
            return Seen::Unread;
        };
        match self.repos.mark(goal, TaskGit::of(task)).await {
            Ok(Some(mark)) => Seen::Mark(mark),
            Ok(None) | Err(_) => Seen::Unread,
        }
    }

    /// Whether it posted an answer or a warning on the board since then.
    async fn posted_since(&self, id: &str, since: Timestamp) -> bool {
        let wanted = id.to_owned();
        let posts = self
            .store
            .call(move |store| store.crew_task_posts_since(&wanted, since))
            .await;
        posts.is_ok_and(|posts| {
            posts
                .iter()
                .any(|post| matches!(post.kind.as_str(), "answer" | "warning"))
        })
    }

    /// Turns in a row the task got nowhere, while it is counted.
    #[cfg(test)]
    pub(super) fn idle_turns(&self, id: &str) -> Option<u32> {
        self.stalls.tasks().get(id).map(|stall| stall.idle)
    }

    /// 駕駛員 hears that the task got nowhere for a while, once, while it still works; it wakes.
    async fn tell_stalled(&self, id: &str) {
        let found = {
            let state = self.state();
            state
                .tasks
                .get(id)
                .filter(|task| task.state == CrewTaskState::Working)
                .map(|task| {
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

    fn mark(text: &str) -> Seen {
        Seen::Mark(text.to_owned())
    }

    #[test]
    fn three_turns_that_get_nowhere_from_where_it_started_tell_once() {
        let mut stall = Stall::default();
        stall.started_at("a".into());
        assert!(!stall.count(Turned::Went, mark("a")));
        assert!(!stall.count(Turned::Went, mark("a")));
        assert!(stall.count(Turned::Went, mark("a")), "the third in a row");
        assert!(!stall.count(Turned::Went, mark("a")), "once a stall");
    }

    #[test]
    fn without_a_start_mark_the_first_turn_is_where_it_starts() {
        let mut stall = Stall::default();
        assert!(!stall.count(Turned::Went, mark("a")));
        assert!(!stall.count(Turned::Went, mark("a")));
        assert!(!stall.count(Turned::Went, mark("a")));
        assert!(stall.count(Turned::Went, mark("a")));
        // A turn already read, a start mark comes too late to count.
        stall.started_at("z".into());
        assert_eq!(stall.mark.as_deref(), Some("a"));
    }

    #[test]
    fn a_change_a_commit_or_a_report_starts_the_count_again() {
        let mut stall = Stall::default();
        stall.started_at("a".into());
        stall.count(Turned::Went, mark("a"));
        stall.count(Turned::Went, mark("a"));
        assert!(
            !stall.count(Turned::Went, mark("b")),
            "a file changed or a commit"
        );
        assert_eq!(stall.idle, 0);
        stall.count(Turned::Went, mark("b"));
        assert!(!stall.count(Turned::Reported, mark("b")), "a report");
        assert_eq!(stall.idle, 0);
    }

    #[test]
    fn a_worktree_git_cannot_read_is_no_turn() {
        let mut stall = Stall::default();
        stall.started_at("a".into());
        for _ in 0..5 {
            assert!(!stall.count(Turned::Went, Seen::Unread));
        }
        assert_eq!(stall.idle, 0);
        stall.count(Turned::Went, mark("a"));
        stall.count(Turned::Went, mark("a"));
        assert!(
            !stall.count(Turned::Reported, Seen::Unread),
            "a report still counts"
        );
        assert_eq!(stall.idle, 0);
    }

    #[test]
    fn another_card_starts_the_count_anew_and_the_oldest_count_goes_first() {
        let stalls = Stalls::default();
        let (front, back) = ("mfront".to_owned(), "mback".to_owned());
        assert_eq!(stalls.turn_of("t0", Some(&front)), 1);
        assert_eq!(stalls.turn_of("t0", Some(&front)), 2);
        assert_eq!(stalls.turn_of("t0", Some(&back)), 1, "another card");
        for at in 1..MAX_COUNTED {
            stalls.turn_of(&format!("t{at}"), None);
        }
        stalls.turn_of("t1", None);
        stalls.turn_of("tnew", None);
        let tasks = stalls.tasks();
        assert_eq!(tasks.len(), MAX_COUNTED);
        assert!(tasks.contains_key("t1") && tasks.contains_key("tnew"));
        assert!(!tasks.contains_key("t0"), "counted longest ago");
    }

    #[test]
    fn in_the_goal_s_worktree_only_reports_and_posts_count() {
        let mut stall = Stall::default();
        assert!(!stall.count(Turned::Went, Seen::Shared));
        assert!(!stall.count(Turned::Went, Seen::Shared));
        assert!(stall.count(Turned::Went, Seen::Shared));
        assert!(!stall.count(Turned::Reported, Seen::Shared));
        assert_eq!(stall.idle, 0);
    }
}
