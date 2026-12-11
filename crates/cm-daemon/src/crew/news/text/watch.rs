//! A watch of 駕駛員's in words: what became of it, and of the words it sent.

use super::{MAX_LINE_CHARS, quoted};
use crate::crew::news::Sent;

/// How it went, and what to do next; `times` is how often one that goes on held so far.
pub(super) fn how(met: bool, is_cancelled: bool, times: Option<u32>) -> (String, &'static str) {
    let times_said = |times: u32| match times {
        1 => "1 time".to_owned(),
        times => format!("{times} times"),
    };
    match (met, is_cancelled, times) {
        (true, _, Some(times)) => (
            format!("happened, {} so far; it goes on", times_said(times)),
            "act on it if need be; it goes on until its time runs out or you cancel it.",
        ),
        (true, _, None) => ("happened".to_owned(), "act on it."),
        (false, true, _) => (
            "ended: the person cancelled it".to_owned(),
            "go on without it, or ask them if you cannot.",
        ),
        (false, false, Some(times)) => (
            format!(
                "ended as its time ran out; it happened {}",
                times_said(times)
            ),
            "add it again if you still need it.",
        ),
        (false, false, None) => ("did not happen in time".to_owned(), "act on it."),
    }
}

/// The line on what it sent, as `then_send` asked.
pub(super) fn sent(sent: &Sent) -> String {
    match sent {
        Sent::To { task, title } => {
            format!("\nYour message went to {} ({task}).", quoted(title))
        }
        Sent::Not { task, why } => {
            let why = crate::team::stream::clean(why, MAX_LINE_CHARS);
            let why = Some(why.trim_end_matches('.'))
                .filter(|why| !why.is_empty())
                .unwrap_or("it could not be sent");
            format!("\nYour message to {task} was not sent: {why}.")
        }
    }
}
