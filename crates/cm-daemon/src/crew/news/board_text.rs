//! The board's news in 駕駛員's words (`docs/crew-board.md`〈駕駛員〉): a question passed up to it,
//! and the lines that go with its next news. Every sentence is in `newsLines.json`, which the
//! app and the phone read back by.

use cm_proto::CrewPassUp;

use crate::crew::threads::BoardNews;

/// Most names of tasks told of at once.
const MAX_NAMED: usize = 20;

/// `name (task)`, or the one that is known.
fn who(name: &str, task: Option<&str>) -> String {
    let name = crate::team::stream::clean(name, 80);
    match task {
        Some(task) if !name.is_empty() => format!("{name} ({task})"),
        Some(task) => task.to_owned(),
        None if name.is_empty() => "a member".to_owned(),
        None => name,
    }
}

fn paths_part(paths: &[String], data: &dyn Fn(&str) -> String) -> String {
    if paths.is_empty() {
        return String::new();
    }
    format!("\nPaths:\n{}", data(&paths.join("\n")))
}

/// Said of a post read from a member's last words (`CM-POST`) rather than posted with the tool.
const FROM_TEXT: &str = "Read from the member's text, not posted with the tool.";

fn text_line(from_text: bool) -> String {
    if from_text {
        format!("\n{FROM_TEXT}")
    } else {
        String::new()
    }
}

/// Why a question is 駕駛員's, when it was not asked of it.
fn why_line(why: CrewPassUp, meant: &str) -> Option<String> {
    match why {
        CrewPassUp::Named => None,
        CrewPassUp::CannotAnswer => Some(format!("It was for {meant}, which cannot answer now.")),
        CrewPassUp::Unanswered => {
            Some(format!("It was for {meant}, which did not answer in time."))
        }
        CrewPassUp::Withdrawn => Some(format!(
            "It was for {meant}, which was moved, stopped or closed before it read it."
        )),
        CrewPassUp::TooLong => Some("Its thread went past four posts of members.".to_owned()),
        CrewPassUp::LeadOnly => Some("The board reaches only you for now.".to_owned()),
        CrewPassUp::ByYou => Some("The person passed it to you.".to_owned()),
    }
}

pub(super) fn entry(
    board: &BoardNews,
    data: &dyn Fn(&str) -> String,
    cut: &dyn Fn(&str) -> String,
) -> String {
    match board {
        BoardNews::PassedUp {
            thread,
            why,
            from,
            from_name,
            meant_for,
            meant_for_name,
            text,
            paths,
            from_text,
            ..
        } => {
            let meant = match (meant_for_name.as_deref(), meant_for.as_deref()) {
                (None, None) => "its owner".to_owned(),
                (name, task) => who(name.unwrap_or_default(), task),
            };
            let why_line = why_line(*why, &meant)
                .map(|line| format!("\n{line}"))
                .unwrap_or_default();
            let instead = match (why, meant_for) {
                (CrewPassUp::CannotAnswer, Some(task)) => {
                    format!(" To have {task} answer it instead, send it a message.")
                }
                _ => String::new(),
            };
            format!(
                "{} asks you on the board:\n{}{}{why_line}{}\nNext: answer it with board (op post, kind answer, thread {thread}), or settle it with a decision.{instead}",
                who(from_name, from.as_deref()),
                data(&cut(text)),
                paths_part(paths, data),
                text_line(*from_text),
            )
        }
        BoardNews::Answered {
            thread,
            by,
            by_name,
            text,
            ..
        } => format!(
            "{} answered your board question:\n{}\nNext: go on with what you asked it for; board (op read, thread {thread}) has the whole thread.",
            who(by_name, by.as_deref()),
            data(&cut(text)),
        ),
        BoardNews::Warned {
            from,
            from_name,
            text,
            paths,
            owners_left,
            from_text,
            ..
        } => {
            let left = if *owners_left > 0 {
                format!(
                    "\n{owners_left} more owners of its paths were not told: a post reaches six at most."
                )
            } else {
                String::new()
            };
            format!(
                "{} posts on the board for you:\n{}{}{left}{}\nNext: nothing, unless it needs you; a decision on the board reaches everyone it names.",
                who(from_name, from.as_deref()),
                data(&cut(text)),
                paths_part(paths, data),
                text_line(*from_text),
            )
        }
        BoardNews::WarnedSettled { tasks, names, .. } => {
            let named: Vec<String> = tasks
                .iter()
                .zip(names.iter().map(Some).chain(std::iter::repeat(None)))
                .take(MAX_NAMED)
                .map(|(task, name)| who(name.map_or("", String::as_str), Some(task.as_str())))
                .collect();
            let more = match tasks.len().saturating_sub(MAX_NAMED) {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            format!(
                "A board warning reached tasks that are done or stopped: {}{more}. They read it if they go on.\nNext: nothing, or send one a message if it must act on it now.",
                named.join(", ")
            )
        }
        BoardNews::Braked { turns, until } => format!(
            "The board caused {turns} turns this hour, its limit: members' posts reach only you until {until}.\nNext: answer what is passed up to you; members' posts come to you as news meanwhile."
        ),
        BoardNews::Line { text } => format!("Board: {}", cut(text)),
    }
}
