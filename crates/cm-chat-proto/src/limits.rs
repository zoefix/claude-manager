//! The size limits of `protocol.md` (大小限制), and the cuts that keep to them. Bytes are UTF-8;
//! characters are Unicode scalar values. Every cut falls on a character boundary.

use serde::Serialize;
use serde_json::Value;

use crate::card::ViewerKind;

/// One event, as JSON.
pub const MAX_EVENT_BYTES: usize = 256 * 1024;
/// One `chat.events` push to a phone; larger batches go out empty, with `next` only.
pub const MAX_PHONE_BATCH_BYTES: usize = 32 * 1024;
pub const MAX_DESKTOP_BATCH_BYTES: usize = 256 * 1024;
/// One page of `chat.open` events or `chat.items`, and one snapshot.
pub const MAX_PAGE_BYTES: usize = 1024 * 1024;
pub const MAX_PAGE_EVENTS: usize = 400;
pub const MAX_PAGE_ITEMS: u32 = 200;
/// A snapshot holds this many of the newest items, and every card still waiting.
pub const SNAPSHOT_ITEMS: usize = 200;
/// What the daemon keeps of an open conversation's log.
pub const KEPT_EVENTS: usize = 4096;
pub const KEPT_EVENT_BYTES: usize = 4 * 1024 * 1024;
/// Items held in memory per conversation; older ones come from Claude Code's record.
pub const KEPT_ITEMS: usize = 2000;

pub const MAX_ASSISTANT_ITEM_BYTES: usize = 64 * 1024;
pub const MAX_ASSISTANT_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_THINKING_ITEM_BYTES: usize = 16 * 1024;
pub const MAX_THINKING_BYTES: usize = 64 * 1024;
pub const MAX_PLAN_BYTES: usize = 64 * 1024;
/// One page of `chat.itemText`.
pub const ITEM_TEXT_PAGE_BYTES: usize = 256 * 1024;
/// A message a viewer sends.
pub const MAX_SEND_CHARS: usize = 200_000;
pub const MAX_USER_ITEM_BYTES: usize = 64 * 1024;
/// Each string of a tool's input, and the whole input as JSON.
pub const MAX_TOOL_STRING_BYTES: usize = 16 * 1024;
pub const MAX_TOOL_INPUT_BYTES: usize = 32 * 1024;
/// A tool's output, its start and its end when longer.
pub const MAX_TOOL_OUTPUT_BYTES: usize = 16 * 1024;
/// A target, a subject: one line.
pub const MAX_LINE_CHARS: usize = 200;

/// Cards beyond these can be answered on the desktop only.
pub const MAX_QUESTIONS: usize = 4;
/// How many options there are is no matter to a phone given `codex`.
pub const MIN_QUESTION_OPTIONS: usize = 2;
pub const MAX_QUESTION_OPTIONS: usize = 4;
pub const MAX_PERMISSION_OPTIONS: usize = 8;
/// The person's own words: a question's "other", a permission's or a plan's note.
pub const MAX_OTHER_CHARS: usize = 2000;
pub const MAX_NOTE_CHARS: usize = 2000;

pub const MAX_IMAGES: usize = 5;
pub const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_THUMBNAIL_BYTES: usize = 48 * 1024;
/// One piece of `chat.image`.
pub const IMAGE_CHUNK_BYTES: usize = 512 * 1024;
/// One part of an image `chat.addImage` takes in parts, decoded (`remote.md`, 遠端方法).
pub const MAX_IMAGE_PART_BYTES: usize = 192 * 1024;

/// A terminal `chat.start` sizes: larger ones are made these, as for a held terminal.
pub const MAX_TERMINAL_COLS: u16 = 400;
pub const MAX_TERMINAL_ROWS: u16 = 200;

/// A phone's name in [`crate::ViewerRef`].
pub const MAX_VIEWER_NAME_CHARS: usize = 64;
/// The sessions a list entry names as the ones it went on from (`previous`), the newest.
pub const MAX_LIST_PREVIOUS: usize = 16;

pub const MAX_QUEUE: usize = 20;
pub const MAX_QUEUE_PREVIEW_CHARS: usize = 2000;

pub const MAX_KEY_CHARS: usize = 64;
/// Keys whose result the daemon remembers per conversation, for [`KEY_LIFETIME_SECONDS`].
pub const KEPT_KEYS: usize = 1024;
pub const KEY_LIFETIME_SECONDS: u64 = 3600;
/// What the remembered results of one conversation's keys may hold in all. Past it the oldest
/// `withdrawn` results give up their message, and a key sent again gets `done` instead; the
/// keys themselves stay, so nothing is ever done twice.
pub const KEPT_KEY_BYTES: usize = 2 * 1024 * 1024;
/// How long a `chat.addImage` id stays good, for one message.
pub const IMAGE_ID_LIFETIME_SECONDS: u64 = 600;

pub const LIST_PAGE: u32 = 50;
pub const MAX_LIST_PAGE: u32 = 200;

/// The desktop's extension (`crate::desktop`): one `chat.desktop`, pushed at most this often.
pub const MAX_DESKTOP_BYTES: usize = 1024 * 1024;
pub const DESKTOP_PUSHES_PER_SECOND: u32 = 4;
/// Calls of a subagent a task holds, the newest; and its texts' starts.
pub const DESKTOP_TASK_STEPS: usize = 50;
pub const DESKTOP_TASK_RESULT_BYTES: usize = 64 * 1024;
pub const DESKTOP_STEP_OUTPUT_BYTES: usize = 4 * 1024;
/// The running tasks one conversation tells the app's sidebar (`chat.tasks`), the newest; and
/// what each one's texts and its latest call's input keep.
pub const RUNNING_TASKS: usize = 50;
pub const RUNNING_TITLE_CHARS: usize = 200;
pub const RUNNING_DETAIL_CHARS: usize = 100;
pub const RUNNING_STEP_FIELDS: usize = 12;
pub const RUNNING_STEP_STRING_BYTES: usize = 512;
/// What the daemon keeps of one conversation's tasks in all. Past it, the oldest finished
/// tasks give up their calls, then most of their results, then themselves; a running task is
/// never dropped, only made leaner the same way (`protocol.md`, 大小限制).
pub const KEPT_TASK_BYTES: usize = 8 * 1024 * 1024;
/// The outcomes of desktop commands one `chat.desktop` holds, the newest.
pub const DESKTOP_OUTCOMES: usize = 16;
/// What the waiting cards' inputs may take of one `chat.desktop`, as JSON; a card past it has
/// none there, and the desktop draws it from the card's `detail`.
pub const MAX_DESKTOP_CARD_BYTES: usize = 256 * 1024;
/// The app's answer to a request of Claude's, as JSON, and its words.
pub const MAX_APP_ANSWER_BYTES: usize = 64 * 1024;
pub const MAX_APP_MESSAGE_CHARS: usize = 4000;

/// What one phone may ask per minute before `rate_limited`.
pub const MAX_SENDS_PER_MINUTE: u32 = 30;
pub const MAX_ADDED_IMAGES_PER_MINUTE: u32 = 20;
pub const MAX_STARTS_PER_MINUTE: u32 = 10;

const CUT_MARK: &str = "\n…\n";

/// A text as an item holds it: its start, and the whole length when that is more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bounded {
    pub text: String,
    /// Bytes of the whole text (as far as it is kept) when `text` holds less.
    pub total: Option<u32>,
}

/// The longest start of `text` of at most `max` bytes.
pub fn cut_bytes(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The longest end of `text` of at most `max` bytes.
fn tail_bytes(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

/// The first `max` characters of `text`.
pub fn cut_chars(text: &str, max: usize) -> &str {
    match text.char_indices().nth(max) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}

fn byte_count(length: usize) -> u32 {
    u32::try_from(length).unwrap_or(u32::MAX)
}

/// `text` for an item that holds at most `in_item` bytes of it, of a whole kept up to `in_full`.
pub fn bound_text(text: &str, in_item: usize, in_full: usize) -> Bounded {
    let kept = cut_bytes(text, in_full);
    if kept.len() <= in_item {
        return Bounded {
            text: kept.to_owned(),
            total: None,
        };
    }
    Bounded {
        text: cut_bytes(kept, in_item).to_owned(),
        total: Some(byte_count(kept.len())),
    }
}

/// A tool's output: whole up to `max` bytes, else its start and its end around a mark.
pub fn head_and_tail(text: &str, max: usize) -> Bounded {
    if text.len() <= max {
        return Bounded {
            text: text.to_owned(),
            total: None,
        };
    }
    let room = max.saturating_sub(CUT_MARK.len());
    let head = cut_bytes(text, room / 2);
    let tail = tail_bytes(text, room - head.len());
    Bounded {
        text: format!("{head}{CUT_MARK}{tail}"),
        total: Some(byte_count(text.len())),
    }
}

/// The first line of `text` without control characters, at most [`MAX_LINE_CHARS`].
pub fn one_line(text: &str) -> String {
    let line = text.split(['\n', '\r']).next().unwrap_or_default();
    let plain: String = line.chars().filter(|c| !c.is_control()).collect();
    cut_chars(plain.trim(), MAX_LINE_CHARS).to_owned()
}

/// The first [`MAX_QUEUE_PREVIEW_CHARS`] characters of a queued message.
pub fn queue_preview(text: &str) -> &str {
    cut_chars(text, MAX_QUEUE_PREVIEW_CHARS)
}

/// A tool's input with each string cut to [`MAX_TOOL_STRING_BYTES`]; when the whole is still
/// over [`MAX_TOOL_INPUT_BYTES`], `{"truncated": <the start of its JSON>}`, as the plugin
/// sends an input too long to send whole.
pub fn bound_tool_input(input: &Value) -> Value {
    let cut = cut_strings(input);
    let text = cut.to_string();
    if text.len() <= MAX_TOOL_INPUT_BYTES {
        return cut;
    }
    // Quoting the JSON again at most doubles it.
    let start = cut_bytes(&text, MAX_TOOL_INPUT_BYTES / 2 - 16);
    serde_json::json!({ "truncated": start })
}

fn cut_strings(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(cut_bytes(text, MAX_TOOL_STRING_BYTES).to_owned()),
        Value::Array(items) => Value::Array(items.iter().map(cut_strings).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), cut_strings(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// `text` in pieces of at most `max` bytes, for streamed pieces that would make an event too
/// large. `max` below 4 is taken as 4, the longest character.
pub fn split_text(text: &str, max: usize) -> Vec<&str> {
    let max = max.max(4);
    let mut pieces = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let piece = cut_bytes(rest, max);
        pieces.push(piece);
        rest = &rest[piece.len()..];
    }
    pieces
}

/// How many bytes `value` takes as JSON.
pub fn encoded_len<T: Serialize>(value: &T) -> Result<usize, serde_json::Error> {
    struct Counter(usize);
    impl std::io::Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut counter = Counter(0);
    serde_json::to_writer(&mut counter, value)?;
    Ok(counter.0)
}

/// The largest `chat.events` push for a viewer.
pub fn batch_limit(viewer: ViewerKind) -> usize {
    match viewer {
        ViewerKind::Desktop => MAX_DESKTOP_BATCH_BYTES,
        ViewerKind::Phone | ViewerKind::Unknown => MAX_PHONE_BATCH_BYTES,
    }
}

/// 1–64 of `[A-Za-z0-9_-]`: a command's key, and the ids viewers pass back.
pub fn is_valid_key(key: &str) -> bool {
    (1..=MAX_KEY_CHARS).contains(&key.len())
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// The base64 length of `bytes` bytes, padded.
pub fn base64_len(bytes: usize) -> usize {
    bytes.div_ceil(3) * 4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_on_character_boundaries() {
        assert_eq!(cut_bytes("你好", 4), "你");
        assert_eq!(cut_bytes("你好", 6), "你好");
        assert_eq!(cut_chars("你好嗎", 2), "你好");
        assert_eq!(tail_bytes("你好", 4), "好");
    }

    #[test]
    fn keeps_the_start_and_end_of_a_long_output() {
        let text = format!("{}{}", "a".repeat(20_000), "z".repeat(20_000));
        let cut = head_and_tail(&text, MAX_TOOL_OUTPUT_BYTES);
        assert!(cut.text.len() <= MAX_TOOL_OUTPUT_BYTES);
        assert!(cut.text.starts_with('a') && cut.text.ends_with('z'));
        assert!(cut.text.contains(CUT_MARK));
        assert_eq!(cut.total, Some(40_000));
    }

    #[test]
    fn splits_text_into_whole_characters() {
        let pieces = split_text("你好嗎", 4);
        assert_eq!(pieces, ["你", "好", "嗎"]);
        assert!(split_text("", 10).is_empty());
    }
}
