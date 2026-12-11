//! The board on 駕駛員's open items and handover page (`docs/crew-board.md`〈駕駛員〉): threads
//! passed up to it or to the person, and the goal's pinned decisions, so that a new conversation
//! neither forgets nor undoes them. What members wrote stands between data marks.

use cm_proto::{CrewPassUp, CrewPost, CrewPoster, CrewPosterKind, CrewThread, CrewThreadState};

use super::open::at;
use crate::crew::Crew;

const MAX_TEXT_CHARS: usize = 200;

impl Crew {
    /// The goal's threads that wait for 駕駛員 or the person, the oldest first; none when the
    /// board cannot be read.
    pub(super) async fn passed_threads(&self, goal: &str) -> Vec<CrewThread> {
        let Ok(page) = self.board_page(goal, Default::default(), None).await else {
            return Vec::new();
        };
        let mut threads: Vec<CrewThread> = page
            .threads
            .into_iter()
            .filter(|thread| thread.state == CrewThreadState::WithLead || thread.is_for_you)
            .collect();
        threads.sort_by_key(|thread| thread.updated_at);
        threads
    }
}

fn poster(poster: &CrewPoster) -> String {
    match poster.kind {
        CrewPosterKind::Task => match (&poster.name, &poster.task) {
            (Some(name), Some(task)) => {
                format!("{} ({task})", crate::team::stream::clean(name, 60))
            }
            (None, Some(task)) => task.clone(),
            _ => "a member".to_owned(),
        },
        CrewPosterKind::Lead => "you".to_owned(),
        CrewPosterKind::You => "the person".to_owned(),
        CrewPosterKind::System => "Claude Manager".to_owned(),
    }
}

fn quoted(text: &str, mark: &str) -> String {
    let text = crate::team::stream::clean(text, MAX_TEXT_CHARS).replace(mark, "·");
    format!("<data {mark}>\n{text}\n</data {mark}>")
}

fn why(passed: Option<CrewPassUp>) -> &'static str {
    match passed {
        Some(CrewPassUp::Named) | None => "asked of you",
        Some(CrewPassUp::CannotAnswer) => "the one asked cannot answer now",
        Some(CrewPassUp::Unanswered) => "the one asked did not answer in time",
        Some(CrewPassUp::Withdrawn) => "the one asked left the task first",
        Some(CrewPassUp::TooLong) => "its thread ran too long",
        Some(CrewPassUp::LeadOnly) => "the board reached only you",
        Some(CrewPassUp::ByYou) => "the person passed it to you",
    }
}

/// A thread passed up: who opened it, why it is 駕駛員's (or the person's), and its first words.
pub(super) fn thread_line(thread: &CrewThread, mark: &str) -> String {
    let Some(first) = thread.posts.first() else {
        return format!(
            "- board thread {} (since {})",
            thread.id,
            at(thread.updated_at)
        );
    };
    let whose = if thread.is_for_you {
        "waits for the person".to_owned()
    } else {
        why(thread.passed_up).to_owned()
    };
    format!(
        "- board thread {} from {} ({whose}, since {}):\n{}",
        thread.id,
        poster(&first.by),
        at(thread.updated_at),
        quoted(&first.text, mark)
    )
}

/// A pinned decision: who decided it, when, and its words.
pub(super) fn decision_line(post: &CrewPost, mark: &str) -> String {
    let who = match post.by.kind {
        CrewPosterKind::You => "the person",
        _ => "a pilot",
    };
    let whom = if post.is_to_all { ", for everyone" } else { "" };
    format!(
        "- decided by {who}{whom} ({}, thread {}):\n{}",
        at(post.at),
        post.thread,
        quoted(&post.text, mark)
    )
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;

    fn post(by: CrewPosterKind, text: &str) -> CrewPost {
        CrewPost {
            id: "p1".into(),
            thread: "h1".into(),
            kind: cm_proto::CrewPostKind::Question,
            by: CrewPoster {
                kind: by,
                task: Some("t00002".into()),
                member: None,
                name: Some("前端".into()),
            },
            to: Vec::new(),
            is_to_all: false,
            paths: Vec::new(),
            text: text.into(),
            fact: None,
            at: Timestamp::UNIX_EPOCH,
        }
    }

    #[test]
    fn a_passed_thread_says_who_why_and_its_words_as_data() {
        let thread = CrewThread {
            id: "h1".into(),
            project: "g".into(),
            goal: "o".into(),
            kind: cm_proto::CrewPostKind::Question,
            state: CrewThreadState::WithLead,
            passed_up: Some(CrewPassUp::Unanswered),
            is_for_you: false,
            can_wake: None,
            posts: vec![post(CrewPosterKind::Task, "401 or 403? mark-x")],
            at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        };
        let line = thread_line(&thread, "mark-x");
        assert!(
            line.starts_with(
                "- board thread h1 from 前端 (t00002) (the one asked did not answer in time, since "
            ),
            "{line}"
        );
        assert!(
            line.contains("<data mark-x>\n401 or 403? ·\n</data mark-x>"),
            "{line}"
        );
        let decided = decision_line(&post(CrewPosterKind::You, "Keychain only."), "m");
        assert!(
            decided.starts_with("- decided by the person ("),
            "{decided}"
        );
        assert!(decided.contains("thread h1"), "{decided}");
    }
}
