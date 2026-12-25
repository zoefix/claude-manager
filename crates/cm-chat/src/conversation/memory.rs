//! What a conversation takes in memory, about, for the service's bound on all of them
//! (`stage2.md`, 上限與記憶體): items and their whole texts, the log, the queue and what goes in,
//! the tasks, the desktop's state and the keys' results. Items are counted as they change; the
//! rest is counted when asked. Letting the whole texts go is the first thing the service does
//! when there is too much: `chat.itemText` then reads Claude Code's record instead.

use cm_chat_proto::ItemBody;
use cm_chat_proto::limits::{MAX_EVENT_BYTES, encoded_len};
use serde_json::Value;

use super::Conversation;
use super::desktop::Desktop;
use super::desktop_command::SwitchResult;
use super::items::Entry;

/// Room for what a record holds beside its texts.
const RECORD_ROOM: usize = 64;

/// Room for what an entry holds beside its texts, the print of a whole text it let go included.
const ENTRY_ROOM: usize = 256;

const _: () = assert!(std::mem::size_of::<super::print::TextPrint>() < ENTRY_ROOM / 2);

/// What an entry takes in memory, about: texts as they are, the rest as its JSON.
pub(crate) fn entry_bytes(entry: &Entry) -> usize {
    let item = &entry.item;
    let body = match &item.body {
        ItemBody::Assistant { text, .. }
        | ItemBody::Thinking { text, .. }
        | ItemBody::Command { text, .. } => text.len(),
        ItemBody::User { text, images, .. } => {
            text.len()
                + images
                    .iter()
                    .map(|image| image.id.len() + image.thumbnail.as_ref().map_or(0, String::len))
                    .sum::<usize>()
        }
        _ => encoded_len(item).unwrap_or(MAX_EVENT_BYTES),
    };
    let request = entry
        .request
        .as_ref()
        .map_or(0, |request| encoded_len(request).unwrap_or(MAX_EVENT_BYTES));
    ENTRY_ROOM
        + item.id.len()
        + item.fallback.as_ref().map_or(0, String::len)
        + body
        + request
        + entry.full.as_ref().map_or(0, String::len)
        + entry.reference.as_ref().map_or(0, String::len)
}

/// What a JSON value takes, about: its texts and a little for every value.
pub(crate) fn value_bytes(value: &Value) -> usize {
    RECORD_ROOM / 4
        + match value {
            Value::String(text) => text.len(),
            Value::Array(values) => values.iter().map(value_bytes).sum(),
            Value::Object(fields) => fields
                .iter()
                .map(|(key, value)| key.len() + value_bytes(value))
                .sum(),
            Value::Null | Value::Bool(_) | Value::Number(_) => 0,
        }
}

fn text_bytes<'a>(texts: impl IntoIterator<Item = &'a str>) -> usize {
    texts.into_iter().map(str::len).sum()
}

fn desktop_bytes(desktop: &Desktop) -> usize {
    let commands: usize = desktop
        .commands
        .iter()
        .map(|command| RECORD_ROOM + command.name.len() + command.description.len())
        .sum();
    let servers: usize = desktop
        .mcp_servers
        .iter()
        .flatten()
        .map(|server| RECORD_ROOM + server.name.len() + server.error.len())
        .sum();
    let plan: usize = desktop
        .plan
        .iter()
        .map(|item| RECORD_ROOM + item.content.len())
        .sum();
    let usage = desktop.usage.as_ref().map_or(0, |usage| {
        RECORD_ROOM
            + usage
                .rate_limits
                .iter()
                .map(|limit| {
                    RECORD_ROOM + limit.kind.len() + limit.resets_at.as_ref().map_or(0, String::len)
                })
                .sum::<usize>()
    });
    let context = desktop.context.as_ref().map_or(0, |(.., categories)| {
        categories
            .iter()
            .map(|category| RECORD_ROOM + category.name.len() + category.kind.len())
            .sum()
    });
    let modes = &desktop.modes;
    let texts = text_bytes(
        [
            desktop.suggestion.as_deref(),
            desktop.session_cwd.as_deref(),
            desktop
                .ultracode_reply
                .as_ref()
                .map(|reply| reply.text.as_str()),
            modes.output_style.as_deref(),
        ]
        .into_iter()
        .flatten(),
    ) + text_bytes(modes.output_styles.iter().map(String::as_str))
        + desktop
            .announcements
            .as_ref()
            .map_or(0, |told| text_bytes(told.texts.iter().map(String::as_str)));
    let outcomes: usize = desktop
        .outcomes
        .iter()
        .map(|outcome| {
            let reason = match &outcome.result {
                SwitchResult::Failed {
                    reason: Some(reason),
                } => reason.len(),
                _ => 0,
            };
            RECORD_ROOM + outcome.key.len() + reason
        })
        .sum::<usize>()
        + desktop.cli.as_ref().map_or(0, String::len);
    RECORD_ROOM * 4 + commands + servers + plan + usage + context + texts + outcomes
}

impl Conversation {
    /// About how many bytes this conversation holds in memory. It grows with what the
    /// conversation holds and shrinks with what it lets go, such as by
    /// [`Conversation::drop_full_texts`].
    pub fn approx_bytes(&self) -> usize {
        let open = self.open_block.as_ref().map_or(0, |open| open.bytes());
        let unnumbered = self
            .unnumbered
            .as_ref()
            .map_or(0, |(_, id, text)| id.len() + text.len());
        let tasks = self.tasks.bytes();
        let own = std::mem::size_of::<Self>()
            + self.items.bytes()
            + self.log.bytes()
            + self.queue.bytes()
            + self.reach.bytes()
            + self.delivery.bytes()
            + tasks
            + desktop_bytes(&self.desktop)
            + self.keys.bytes()
            + self.desktop_keys.bytes()
            + open
            + unnumbered
            + self.title.len()
            + self.cwd.len();
        own + self
            .successor
            .as_ref()
            .map_or(0, |successor| successor.approx_bytes())
    }

    /// The bytes whole texts take, which [`Conversation::drop_full_texts`] would free.
    pub fn full_text_bytes(&self) -> usize {
        self.items.full_bytes()
            + self
                .successor
                .as_ref()
                .map_or(0, |successor| successor.full_text_bytes())
    }

    /// Lets go of the whole texts of the items that hold only their start; their pages of
    /// `chat.itemText` come from Claude Code's record from now on, a reply's and thinking's
    /// found by the print each keeps instead ([`super::ItemText::InRecord`]). The bytes it
    /// freed. The text still streaming is kept.
    pub fn drop_full_texts(&mut self) -> usize {
        let theirs = self
            .successor
            .as_mut()
            .map_or(0, |successor| successor.drop_full_texts());
        self.items.drop_full() + theirs
    }
}
