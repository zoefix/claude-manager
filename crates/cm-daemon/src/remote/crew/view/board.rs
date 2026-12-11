//! A goal's board as a phone reads it (`crew4`, `docs/crew-board.md`): threads, posts, the hour's
//! budget, and a task's board mark and verification. What a member or 駕駛員 wrote is a model's
//! words: places as a phone reads them, each line that looks like it holds a key replaced with
//! `…`, cut. Paths stay relative to the repository; one outside it keeps only its last name.

use std::collections::HashMap;

use cm_proto as local;
use cm_remote::api as phone;
use cm_remote::api::limits::{
    CREW_LINE_BYTES, CREW_POST_BYTES, CREW_POST_PREVIEW_BYTES, CREW_THREAD_PREVIEW_POSTS,
    MAX_CREW_BOARD_DECISIONS, MAX_CREW_BOARD_THREADS, MAX_CREW_POST_PATHS,
};

use super::text::Places;
use super::{View, name_of, words};

/// The titles of the tasks that wrote posts or were sent them, by id.
pub(crate) type Titles = HashMap<String, String>;

/// Those a post went to a phone is shown: named tasks, 駕駛員, the person and the computer's own.
const MAX_RECIPIENTS: usize = 12;

// A page of the computer's board holds no more threads than a phone's, so its `next` is the
// phone's too.
const _: () = assert!(cm_proto::MAX_CREW_BOARD_PAGE <= MAX_CREW_BOARD_THREADS);

impl View {
    /// Places the words of a goal's board may name.
    fn places_of_board(&self, project: &str, goal: &str) -> Places {
        match self.crew.goal_view(goal) {
            Ok(found) => self.places_of_goal(project, &found.folder),
            Err(_) => self.places_in(project),
        }
    }

    /// The titles of the tasks `posts` name, closed ones too, as long as the computer keeps them.
    pub(crate) async fn titles<'a>(
        &self,
        posts: impl IntoIterator<Item = &'a local::CrewPost>,
    ) -> Titles {
        let mut wanted: Vec<&str> = posts
            .into_iter()
            .flat_map(|post| std::iter::once(&post.by).chain(post.to.iter().map(|to| &to.who)))
            .filter_map(|poster| poster.task.as_deref())
            .collect();
        wanted.sort_unstable();
        wanted.dedup();
        let mut titles = Titles::new();
        for id in wanted {
            if let Ok(task) = self.crew.task_view(id).await {
                titles.insert(id.to_owned(), task.title);
            }
        }
        titles
    }

    /// A page of a goal's board: each thread with the post that opened it and its latest.
    pub(crate) fn board(&self, board: &local::CrewBoard, titles: &Titles) -> phone::CrewBoard {
        let local::CrewBoard {
            project,
            goal,
            threads,
            decisions,
            budget,
            next,
        } = board;
        let places = self.places_of_board(project, goal);
        phone::CrewBoard {
            project: project.clone(),
            goal: goal.clone(),
            threads: threads
                .iter()
                .take(MAX_CREW_BOARD_THREADS)
                .map(|thread| self.thread_in(thread, &places, titles, true))
                .collect(),
            decisions: decisions
                .iter()
                .take(MAX_CREW_BOARD_DECISIONS)
                .map(|post| self.post(post, project, &places, titles, CREW_POST_PREVIEW_BYTES))
                .collect(),
            budget: budget_of(budget),
            next: next.clone(),
        }
    }

    /// A thread whole, as `crew.thread` and the crew stream give it before it is fitted.
    pub(crate) fn thread(&self, thread: &local::CrewThread, titles: &Titles) -> phone::CrewThread {
        let places = self.places_of_board(&thread.project, &thread.goal);
        self.thread_in(thread, &places, titles, false)
    }

    /// The board changes the crew stream says: one for each thread that changed, whole, or
    /// only the budget.
    pub(crate) fn board_changes(
        &self,
        change: &local::CrewBoardChange,
        titles: &Titles,
    ) -> Vec<phone::CrewBoardChange> {
        let one = |threads: Vec<phone::CrewThread>| phone::CrewBoardChange {
            project: change.project.clone(),
            goal: change.goal.clone(),
            threads,
            budget: budget_of(&change.budget),
        };
        if change.threads.is_empty() {
            return vec![one(Vec::new())];
        }
        change
            .threads
            .iter()
            .map(|thread| one(vec![self.thread(thread, titles)]))
            .collect()
    }

    fn thread_in(
        &self,
        thread: &local::CrewThread,
        places: &Places,
        titles: &Titles,
        is_preview: bool,
    ) -> phone::CrewThread {
        let local::CrewThread {
            id,
            project,
            goal,
            kind,
            state,
            passed_up,
            is_for_you,
            can_wake,
            posts,
            at,
            updated_at,
        } = thread;
        let (shown, most): (Vec<&local::CrewPost>, usize) = if is_preview {
            (preview(posts), CREW_POST_PREVIEW_BYTES)
        } else {
            (posts.iter().collect(), CREW_POST_BYTES)
        };
        let more = posts.len().saturating_sub(shown.len());
        phone::CrewThread {
            id: id.clone(),
            project: project.clone(),
            goal: goal.clone(),
            kind: words::post_kind(*kind),
            state: words::thread_state(*state),
            passed_up: passed_up.map(words::pass_up),
            is_for_you: *is_for_you,
            can_wake: can_wake.clone(),
            posts: shown
                .into_iter()
                .map(|post| self.post(post, project, places, titles, most))
                .collect(),
            more: (more > 0).then(|| u32::try_from(more).unwrap_or(u32::MAX)),
            at: *at,
            updated_at: *updated_at,
        }
    }

    fn post(
        &self,
        post: &local::CrewPost,
        project: &str,
        places: &Places,
        titles: &Titles,
        most: usize,
    ) -> phone::CrewPost {
        let local::CrewPost {
            id,
            thread,
            kind,
            by,
            to,
            is_to_all,
            paths,
            text,
            fact,
            is_from_text,
            at,
        } = post;
        phone::CrewPost {
            id: id.clone(),
            thread: thread.clone(),
            kind: words::post_kind(*kind),
            by: poster(by, places, titles),
            to: to
                .iter()
                .take(MAX_RECIPIENTS)
                .map(|to| phone::CrewPostTo {
                    who: poster(&to.who, places, titles),
                    stage: words::post_stage(to.stage),
                })
                .collect(),
            is_to_all: *is_to_all,
            paths: paths
                .iter()
                .take(MAX_CREW_POST_PATHS)
                .map(|path| self.relative(project, None, path))
                .collect(),
            text: places.said_text(text, most),
            fact: fact.as_ref().map(|fact| phone::CrewPostFact {
                kind: words::board_fact(fact.kind),
                task: fact.task.clone(),
                title: fact
                    .title
                    .as_deref()
                    .map(|title| places.line(title, CREW_LINE_BYTES)),
            }),
            is_from_text: *is_from_text,
            at: *at,
        }
    }

    /// A task's board mark, for a phone given `crew4`; none when nothing waits.
    pub(super) fn task_board(
        &self,
        board: Option<&local::CrewTaskBoard>,
    ) -> Option<phone::CrewTaskBoard> {
        let board = board.filter(|board| self.crew4 && !board.is_empty())?;
        Some(phone::CrewTaskBoard {
            owed: board.owed,
            warnings: board.warnings,
            asked: board.asked,
        })
    }

    /// Who verifies a task and how far that is, for a phone given `crew4`.
    pub(super) fn verification(
        &self,
        verification: Option<&local::CrewVerification>,
    ) -> Option<phone::CrewVerification> {
        let local::CrewVerification {
            state,
            member,
            member_name,
            chosen,
            skip,
            review,
            round,
            is_same_family,
        } = verification.filter(|_| self.crew4)?;
        Some(phone::CrewVerification {
            state: words::verify_state(*state),
            member: member.clone(),
            member_name: member_name.as_deref().map(name_of),
            chosen: chosen.map(words::verify_choice),
            skip: skip.map(words::verify_skip),
            review: review.clone(),
            round: *round,
            round_limit: if *state == local::CrewVerifyState::Skipped {
                0
            } else {
                local::MAX_CREW_REVIEW_ROUNDS
            },
            is_same_family: *is_same_family,
        })
    }
}

/// The post that opened a thread and its latest.
fn preview(posts: &[local::CrewPost]) -> Vec<&local::CrewPost> {
    let latest = posts
        .len()
        .saturating_sub(CREW_THREAD_PREVIEW_POSTS.saturating_sub(1))
        .max(1);
    posts
        .iter()
        .take(1)
        .chain(posts.iter().skip(latest))
        .collect()
}

/// Who wrote a post or was sent it; a task's title as a task's is shown, on one line.
fn poster(poster: &local::CrewPoster, places: &Places, titles: &Titles) -> phone::CrewPoster {
    let local::CrewPoster {
        kind,
        task,
        member,
        name,
    } = poster;
    phone::CrewPoster {
        kind: words::poster_kind(*kind),
        task: task.clone(),
        title: task
            .as_deref()
            .and_then(|task| titles.get(task))
            .map(|title| places.line(&one_line(title), CREW_LINE_BYTES)),
        member: member.clone(),
        name: name.as_deref().map(name_of),
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn budget_of(budget: &local::CrewBoardBudget) -> phone::CrewBoardBudget {
    let local::CrewBoardBudget {
        turns,
        limit,
        mode,
        braked_until,
    } = budget;
    phone::CrewBoardBudget {
        turns: *turns,
        limit: *limit,
        mode: words::board_mode(*mode),
        braked_until: *braked_until,
    }
}

#[cfg(all(test, unix))]
#[path = "board_tests.rs"]
mod tests;
