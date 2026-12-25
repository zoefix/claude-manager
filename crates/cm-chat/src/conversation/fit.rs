//! Each item small enough for one event, however much it was given: what matters least goes
//! first, and an item that cannot shrink further is left as `Unknown`.

use cm_chat_proto::limits::{MAX_EVENT_BYTES, cut_bytes, encoded_len};
use cm_chat_proto::{CardAsk, ChatItem, ItemBody};

/// Room for the event around an item.
const EVENT_ROOM: usize = 1024;

fn halve(text: &mut String) -> bool {
    if text.is_empty() {
        return false;
    }
    let kept = cut_bytes(text, text.len() / 2).len();
    text.truncate(kept);
    true
}

/// One step smaller, giving up what matters least first; false when nothing is left to give.
fn shrink(body: &mut ItemBody) -> bool {
    match body {
        ItemBody::Tool(call) => {
            if call.detail.take().is_some() || call.input.take().is_some() {
                return true;
            }
            call.output.as_mut().is_some_and(halve)
        }
        ItemBody::Card(card) => match &mut card.ask {
            CardAsk::Permission {
                description,
                detail,
                subject,
                ..
            } => detail.take().is_some() || description.take().is_some() || halve(subject),
            CardAsk::Question { questions, .. } => match questions.len() {
                0 => false,
                1 => questions
                    .iter_mut()
                    .any(|question| halve(&mut question.text)),
                count => {
                    questions.truncate(count / 2);
                    true
                }
            },
            CardAsk::PlanReview { plan, .. } => halve(plan),
            CardAsk::SubSession { prompt, title, .. } => halve(prompt) || halve(title),
            CardAsk::Unknown => false,
        },
        ItemBody::User { text, .. }
        | ItemBody::Assistant { text, .. }
        | ItemBody::Thinking { text, .. }
        | ItemBody::Command { text, .. } => halve(text),
        ItemBody::TaskResult { summary, title, .. } => halve(summary) || halve(title),
        ItemBody::Worktree { name, .. } => halve(name),
        ItemBody::Notice { params, .. } => params.pop_last().is_some(),
        ItemBody::TurnEnd { files, .. } => {
            let kept = files.len() / 2;
            let is_cut = kept < files.len();
            files.truncate(kept);
            is_cut
        }
        ItemBody::Unknown => false,
    }
}

/// The bytes a string takes in JSON, quotes and escapes included.
fn json_text_len(text: &str) -> usize {
    text.chars()
        .map(|c| match c {
            '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
            c if c < ' ' => 6,
            c => c.len_utf8(),
        })
        .sum::<usize>()
        + 2
}

/// Whether an item surely fits without measuring it: a text item whose text does.
fn surely_fits(item: &ChatItem, limit: usize) -> bool {
    match &item.body {
        ItemBody::User { text, images, .. } => {
            images.is_empty() && json_text_len(text) + item.id.len() + EVENT_ROOM <= limit
        }
        ItemBody::Assistant { text, .. } | ItemBody::Thinking { text, .. } => {
            json_text_len(text) + item.id.len() + EVENT_ROOM <= limit
        }
        _ => false,
    }
}

/// Makes an item small enough for one event, however much it was given.
pub(crate) fn fit(item: &mut ChatItem) {
    let limit = MAX_EVENT_BYTES - EVENT_ROOM;
    if surely_fits(item, limit) {
        return;
    }
    while encoded_len(item).unwrap_or(usize::MAX) > limit {
        if !shrink(&mut item.body) {
            item.body = ItemBody::Unknown;
            return;
        }
    }
}
