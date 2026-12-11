//! The handover page in words, as a new pilot conversation reads it: every item on a line, newest
//! first in each part, then what each asks, came to or said last, as far as room is left.

use std::collections::HashMap;

use cm_proto::{
    CrewAskKind, CrewHandInState, CrewHandover, CrewHandoverAnswer, CrewHandoverMerge, CrewJob,
    CrewLanding, CrewLandingState, CrewQuestionKind, CrewTask, CrewTaskState, CrewWatch,
};

use super::super::open::{ask_line, at, listed, task_line, watch_line};
use super::super::text::boundary;
use crate::crew::board::record::word;
use crate::crew::jobs::without_secrets;
use crate::crew::waits::condition_words;
use crate::team::stream::clean;

/// Most bytes of the page.
pub(super) const MAX_BYTES: usize = 15 * 1024;
/// Room kept for the line that says what was left out, as `listed` keeps it.
const ROOM_FOR_MORE: usize = 80;
const MAX_TITLE_CHARS: usize = 60;
const MAX_COMMAND_CHARS: usize = 120;
const MAX_QUESTION_CHARS: usize = 200;
const MAX_OPTIONS_CHARS: usize = 100;
const MAX_CONCLUSION_CHARS: usize = 200;
const MAX_WORDS_CHARS: usize = 160;
const MAX_REASON_CHARS: usize = 160;
const MAX_ANSWER_CHARS: usize = 300;

/// What the page is made of.
pub(super) struct Facts {
    pub(super) page: CrewHandover,
    pub(super) landing: Option<CrewLanding>,
    /// By task, what its member said at the end of its latest turn.
    pub(super) words: HashMap<String, String>,
}

/// One thing on the page: its line, then what more of it is told while there is room: first
/// what it asks, came to or stopped on, then what its member said last.
struct Item {
    line: String,
    detail: Option<String>,
    words: Option<String>,
}

impl Item {
    fn of(line: String) -> Self {
        Self {
            line,
            detail: None,
            words: None,
        }
    }
}

/// The page in words: first what waits for the pilot or the person, then what goes on by itself.
pub(super) fn compose(facts: &Facts) -> String {
    let page = &facts.page;
    let mark = boundary();
    let tasks = |state: CrewTaskState| {
        page.tasks
            .iter()
            .filter(|task| task.state == state)
            .map(|task| task_item(task, &page.tasks, facts.words.get(&task.id), &mark))
            .collect()
    };
    let lines = |lines: Vec<String>| lines.into_iter().map(Item::of).collect();
    let asks = page.asks.iter().map(|ask| ask_line(ask, &mark)).collect();
    let hand_ins = page
        .tasks
        .iter()
        .filter_map(|task| hand_in_line(task, &mark))
        .collect();
    let watches = page.watches.iter().map(watch_line).collect();
    let waits = page
        .waits
        .iter()
        .map(|wait| wait_line(wait, &mark))
        .collect();
    let jobs = page.jobs.iter().map(job_line).collect();
    let landing = facts.landing.as_ref().and_then(landing_line);
    let answered = page
        .answered
        .iter()
        .map(|answer| answer_line(answer, &mark))
        .collect();
    let merged = page.merged.iter().map(merge_line).collect();
    laid_out(
        vec![
            ("Tasks that ask:", tasks(CrewTaskState::Asking)),
            ("Tasks done, not closed:", tasks(CrewTaskState::Done)),
            ("Tasks stopped:", tasks(CrewTaskState::Stopped)),
            ("Waiting for the person:", lines(asks)),
            ("Tasks at work:", tasks(CrewTaskState::Working)),
            ("Tasks waiting:", tasks(CrewTaskState::Waiting)),
            ("Hand-ins under way:", lines(hand_ins)),
            ("You watch (timers too):", lines(watches)),
            ("Members wait:", lines(waits)),
            ("Jobs running:", lines(jobs)),
            ("Landing:", lines(landing.into_iter().collect())),
            ("The person answered today:", lines(answered)),
            ("Merged today:", lines(merged)),
        ],
        MAX_BYTES,
    )
}

/// Every item's line, as `listed` lays them out, cut as it cuts them when they do not all fit.
/// When they do, what more each tells goes under its line in the order of the page, details
/// before last words, until the first that finds no room; a line then says how many more have
/// more to tell.
fn laid_out(mut sections: Vec<(&str, Vec<Item>)>, max: usize) -> String {
    let budget = max.saturating_sub(ROOM_FOR_MORE);
    let size: usize = sections
        .iter()
        .filter(|(_, items)| !items.is_empty())
        .map(|(head, items)| {
            head.len() + 1 + items.iter().map(|item| item.line.len() + 1).sum::<usize>()
        })
        .sum();
    if size > budget {
        let short: Vec<(&str, Vec<String>)> = sections
            .into_iter()
            .map(|(head, items)| (head, items.into_iter().map(|item| item.line).collect()))
            .collect();
        return listed(&short, max);
    }
    let mut room = budget - size;
    let mut left_out = 0;
    let mut is_full = false;
    for item in sections.iter_mut().flat_map(|(_, items)| items.iter_mut()) {
        let Some(detail) = &item.detail else { continue };
        if !is_full && detail.len() < room {
            room -= detail.len() + 1;
        } else {
            is_full = true;
            item.detail = None;
            item.words = None;
            left_out += 1;
        }
    }
    let mut is_full = false;
    for item in sections.iter_mut().flat_map(|(_, items)| items.iter_mut()) {
        let Some(words) = &item.words else { continue };
        if !is_full && words.len() < room {
            room -= words.len() + 1;
        } else {
            is_full = true;
            item.words = None;
            left_out += 1;
        }
    }
    let mut text = String::new();
    for (head, items) in &sections {
        if items.is_empty() {
            continue;
        }
        text.push_str(head);
        text.push('\n');
        for item in items {
            let told = [Some(&item.line), item.detail.as_ref(), item.words.as_ref()];
            for line in told.into_iter().flatten() {
                text.push_str(line);
                text.push('\n');
            }
        }
    }
    if left_out > 0 {
        text.push_str(&format!(
            "…{left_out} more have more to tell: `read` them, up to 10 in one call.\n"
        ));
    }
    text.truncate(text.trim_end().len());
    text
}

/// A task's line, and what it asks, came to or stopped on, and what its member said last where
/// that says more.
fn task_item(task: &CrewTask, tasks: &[CrewTask], words: Option<&String>, mark: &str) -> Item {
    let (detail, told) = match task.state {
        CrewTaskState::Asking => match &task.question {
            Some(question) => {
                let command = question
                    .command
                    .as_deref()
                    .filter(|_| question.kind == Some(CrewQuestionKind::Command));
                let detail = match command {
                    Some(command) => {
                        let shown = clean(&without_secrets(command), MAX_COMMAND_CHARS);
                        let whole = if command.chars().count() > MAX_COMMAND_CHARS {
                            ", cut short: read it whole before you decide"
                        } else {
                            ""
                        };
                        format!(
                            "  command of question {}: `{}`{whole}; why: “{}”",
                            question.id,
                            shown.replace('`', "'").replace(mark, "·"),
                            quoted(&question.text, MAX_COMMAND_CHARS, mark)
                        )
                    }
                    None => {
                        let options = if question.options.is_empty() {
                            String::new()
                        } else {
                            format!(
                                " (options: {})",
                                quoted(&question.options.join(" / "), MAX_OPTIONS_CHARS, mark)
                            )
                        };
                        format!(
                            "  question {}: “{}”{options}",
                            question.id,
                            quoted(&question.text, MAX_QUESTION_CHARS, mark)
                        )
                    }
                };
                (Some(detail), Some(question.text.as_str()))
            }
            None => (None, None),
        },
        CrewTaskState::Done => match task.summary.as_deref() {
            Some(summary) => (
                Some(format!(
                    "  conclusion: “{}”",
                    quoted(summary, MAX_CONCLUSION_CHARS, mark)
                )),
                Some(summary),
            ),
            None => (None, None),
        },
        CrewTaskState::Stopped => {
            match task.stop.as_ref().and_then(|stop| stop.detail.as_deref()) {
                Some(detail) => (
                    Some(format!(
                        "  what it said: “{}”",
                        quoted(detail, MAX_REASON_CHARS, mark)
                    )),
                    Some(detail),
                ),
                None => (None, None),
            }
        }
        CrewTaskState::Working => match task.summary.as_deref() {
            Some(note) => (
                Some(format!(
                    "  its note: “{}”",
                    quoted(note, MAX_CONCLUSION_CHARS, mark)
                )),
                Some(note),
            ),
            None => (None, None),
        },
        CrewTaskState::Waiting | CrewTaskState::Closed => {
            return Item::of(task_line(task, tasks));
        }
    };
    let words = words
        .map(|words| words.trim())
        .filter(|words| !words.is_empty() && !told.is_some_and(|told| told.contains(words)))
        .map(|words| {
            format!(
                "  its member said last: “{}”",
                ending(words, MAX_WORDS_CHARS, mark)
            )
        });
    Item {
        line: task_line(task, tasks),
        detail,
        words,
    }
}

/// A hand-in that is under way, or that the project's queue turned down since the task last
/// reported.
fn hand_in_line(task: &CrewTask, mark: &str) -> Option<String> {
    let hand_in = task.hand_in.as_ref()?;
    let is_since = task.settled_at.is_none_or(|settled| settled <= hand_in.at);
    let state = match hand_in.state {
        CrewHandInState::Sending => "being handed in",
        CrewHandInState::Queued if hand_in.by_hand => {
            "handed in, to be marked merged or not by hand"
        }
        CrewHandInState::Queued => "in the project's queue",
        CrewHandInState::Verifying => "being verified",
        CrewHandInState::Merged if is_since && task.settled_at.is_some() => {
            "merged by the queue, not taken in here yet"
        }
        CrewHandInState::Rejected if task.state == CrewTaskState::Done && is_since => "turned down",
        _ => return None,
    };
    let mut parts = vec![state.to_owned()];
    if let Some(position) = hand_in.position {
        parts.push(format!("place {position}"));
    }
    if let Some(id) = hand_in.id.as_deref() {
        parts.push(format!(
            "its id there {}",
            quoted(id, MAX_TITLE_CHARS, mark)
        ));
    }
    if let Some(reason) = hand_in.reason.as_deref() {
        parts.push(format!("why: “{}”", quoted(reason, MAX_REASON_CHARS, mark)));
    }
    Some(format!(
        "- {} “{}”: {}; since {}",
        task.id,
        clean(&task.title, MAX_TITLE_CHARS),
        parts.join(", "),
        at(hand_in.at)
    ))
}

/// What a member waits for with `wait`, and the note it left with it.
fn wait_line(wait: &CrewWatch, mark: &str) -> String {
    let note = wait
        .note
        .as_deref()
        .filter(|note| !note.trim().is_empty())
        .map(|note| format!("; its note: “{}”", quoted(note, MAX_REASON_CHARS, mark)))
        .unwrap_or_default();
    format!(
        "- {} of {}: for {} (until {}){note}",
        wait.id,
        wait.task.as_deref().unwrap_or_default(),
        quoted(&condition_words(&wait.condition), MAX_REASON_CHARS, mark),
        at(wait.deadline)
    )
}

/// Words a member, a program or the queue wrote, on one line and cut at `most` characters,
/// without a line that looks like a secret: the page may go to another account's Claude.
fn quoted(text: &str, most: usize, mark: &str) -> String {
    clean(&flat(text), most).replace(mark, "·")
}

/// The same of the end of what was said, which ends with what matters most.
fn ending(text: &str, most: usize, mark: &str) -> String {
    let flat = flat(text);
    let count = flat.chars().count();
    if count <= most {
        return clean(&flat, most).replace(mark, "·");
    }
    let tail: String = flat.chars().skip(count + 1 - most).collect();
    format!("…{}", clean(&tail, most)).replace(mark, "·")
}

fn flat(text: &str) -> String {
    without_secrets(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn job_line(job: &CrewJob) -> String {
    let whose = job
        .task
        .as_deref()
        .map_or_else(|| "yours".to_owned(), |task| format!("of {task}"));
    let command = clean(&without_secrets(&job.command), MAX_COMMAND_CHARS);
    format!(
        "- {} ({whose}): `{command}`, since {}",
        job.id,
        at(job.started_at)
    )
}

fn landing_line(landing: &CrewLanding) -> Option<String> {
    let into = &landing.into;
    match landing.state {
        CrewLandingState::Open if landing.ahead > 0 => Some(format!(
            "- the goal's branch is {} commits ahead of {into}, not landed",
            landing.ahead
        )),
        CrewLandingState::Blocked => Some(format!(
            "- landing into {into} is blocked{}",
            landing
                .problem
                .map(|problem| format!(" ({})", word(&problem)))
                .unwrap_or_default()
        )),
        CrewLandingState::Landing => Some(format!("- landing into {into}")),
        CrewLandingState::Landed => landing
            .at
            .map(|landed| format!("- landed into {into} at {}", at(landed))),
        CrewLandingState::Open => None,
    }
}

fn answer_line(answer: &CrewHandoverAnswer, mark: &str) -> String {
    let what = match answer.kind {
        CrewAskKind::Report => "a report's line",
        _ => "your question",
    };
    let asked = clean(&answer.text, MAX_ANSWER_CHARS).replace(mark, "·");
    let said = answer.answer.as_deref().map_or_else(
        || "dismissed".to_owned(),
        |said| {
            let said = clean(said, MAX_ANSWER_CHARS).replace(mark, "·");
            format!("answered “{said}”")
        },
    );
    format!("- {what} “{asked}”: {said} ({})", at(answer.at))
}

fn merge_line(merge: &CrewHandoverMerge) -> String {
    format!(
        "- {} “{}” ({}) at {}",
        merge.task,
        clean(&merge.title, MAX_TITLE_CHARS),
        merge.member_name,
        at(merge.at)
    )
}

#[cfg(test)]
mod tests;
