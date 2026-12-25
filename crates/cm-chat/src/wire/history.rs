//! What the bridge answers about past sessions (`history/historyProtocol.ts`, from
//! `guest/claude-gui/history.py`).

use cm_chat_proto::Provider;
use serde::Serialize;
use serde_json::Value;

use super::values::{
    Object, array, clamp_count, is_js_space, is_true, js_trim, long_text, name, number, object,
    session_id, text, text_or_empty, whole,
};

const MAX_TITLE_UNITS: usize = 200;
const MAX_SUMMARY_UNITS: usize = 2000;
const MAX_SESSIONS: usize = 200;
const MAX_CHUNK_ITEMS: usize = 2000;
const MAX_OUTPUT_UNITS: usize = 16 * 1024;
const MAX_IMAGES: u32 = 100;
const MAX_IMAGE_SIDE: u64 = 65_535;
const MAX_IMAGE_CHUNK_UNITS: usize = 1024 * 1024;
const IMAGE_TYPES: &[&str] = &["image/png", "image/jpeg", "image/gif", "image/webp"];

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum HistoryMessage {
    HistoryList {
        request_id: String,
        sessions: Vec<SessionSummary>,
        is_partial: bool,
    },
    HistoryChunk {
        request_id: String,
        items: Vec<HistoryItem>,
    },
    HistoryEnd {
        request_id: String,
        chunks: f64,
        is_partial: bool,
    },
    HistoryImageChunk {
        request_id: String,
        data: String,
    },
    HistoryImageEnd {
        request_id: String,
        chunks: f64,
        media_type: String,
    },
    /// A new session from part of an old one; no id when nothing came before the prompt.
    SessionCopied {
        request_id: String,
        id: Option<String>,
        prompt: String,
        images: u32,
    },
    /// The title Claude Code keeps in a session's file; none while it keeps none.
    SessionTitle {
        request_id: String,
        id: String,
        title: Option<String>,
        is_custom: bool,
    },
    HistoryFailed {
        request_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    /// Empty while nothing names it, as after a first message of only a picture.
    pub title: String,
    /// The first thing the person wrote.
    pub prompt: String,
    pub updated_at: f64,
    /// It only ever ran headless.
    #[serde(skip_serializing_if = "is_false")]
    pub is_headless: bool,
    #[serde(skip_serializing_if = "Provider::is_claude")]
    pub provider: Provider,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "k", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum HistoryItem {
    User {
        text: String,
        images: u32,
        #[serde(rename = "ref")]
        reference: Option<String>,
        /// Width and height of each image as it is drawn, null for one that does not say.
        #[serde(skip_serializing_if = "Option::is_none")]
        sizes: Option<Vec<Option<[u32; 2]>>>,
    },
    Text {
        text: String,
    },
    Thinking {
        text: String,
    },
    Tool {
        id: String,
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        input: Option<Value>,
        is_error: bool,
        output: String,
        /// No result was saved: the session ended before the call did.
        is_open: bool,
        ended: Option<TaskEnded>,
        agent_run: Option<AgentRun>,
    },
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskEnded {
    pub status: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentRun {
    pub model: String,
    pub effort: Option<String>,
}

fn images(value: Option<&Value>) -> u32 {
    clamp_count(number(value).unwrap_or_default(), MAX_IMAGES)
}

fn size(value: &Value) -> Option<[u32; 2]> {
    let [width, height] = value.as_array()?.as_slice() else {
        return None;
    };
    let side = |value| {
        let length = u32::try_from(whole(Some(value), MAX_IMAGE_SIDE)?).ok()?;
        (length > 0).then_some(length)
    };
    Some([side(width)?, side(height)?])
}

fn sizes(value: Option<&Value>) -> Option<Vec<Option<[u32; 2]>>> {
    let sizes = array(value).filter(|sizes| sizes.len() <= MAX_IMAGES as usize)?;
    Some(sizes.iter().map(size).collect())
}

fn parse_session(raw: &Value) -> Option<SessionSummary> {
    let raw = raw.as_object()?;
    Some(SessionSummary {
        id: session_id(raw.get("id"))?,
        title: text(raw.get("title"), MAX_TITLE_UNITS)?,
        prompt: text_or_empty(raw.get("prompt"), MAX_TITLE_UNITS),
        updated_at: number(raw.get("updatedAt"))?,
        is_headless: is_true(raw.get("headless")),
        provider: Provider::Claude,
    })
}

fn parse_item(raw: &Value) -> Option<HistoryItem> {
    let raw = raw.as_object()?;
    let filled = |key| long_text(raw.get(key)).filter(|text| !text.is_empty());
    Some(match raw.get("k")?.as_str()? {
        "user" => HistoryItem::User {
            text: long_text(raw.get("text")).unwrap_or_default(),
            images: images(raw.get("images")),
            reference: session_id(raw.get("ref")),
            sizes: sizes(raw.get("sizes")),
        },
        "text" => HistoryItem::Text {
            text: filled("text")?,
        },
        "thinking" => HistoryItem::Thinking {
            text: filled("text")?,
        },
        "tool" => HistoryItem::Tool {
            id: name(raw.get("id"))?,
            name: name(raw.get("name"))?,
            input: raw.get("input").cloned(),
            is_error: is_true(raw.get("isError")),
            output: text_or_empty(raw.get("output"), MAX_OUTPUT_UNITS),
            is_open: is_true(raw.get("isOpen")),
            ended: object(raw.get("ended")).and_then(|ended| {
                Some(TaskEnded {
                    status: name(ended.get("status"))?,
                    summary: text_or_empty(ended.get("summary"), MAX_SUMMARY_UNITS),
                })
            }),
            agent_run: name(raw.get("agentModel")).map(|model| AgentRun {
                model,
                effort: name(raw.get("agentEffort")),
            }),
        },
        "stopped" => HistoryItem::Stopped,
        _ => return None,
    })
}

fn one_line_title(value: Option<&Value>) -> Option<String> {
    let title = text(value, MAX_TITLE_UNITS)?;
    let mut flat = String::with_capacity(title.len());
    for word in title.split(is_js_space).filter(|word| !word.is_empty()) {
        if !flat.is_empty() {
            flat.push(' ');
        }
        flat.push_str(word);
    }
    let flat = js_trim(&flat);
    (!flat.is_empty()).then(|| flat.to_owned())
}

/// A history answer; `None` without a request id, or for a type it is not.
pub(crate) fn parse_history_message(raw: &Object) -> Option<HistoryMessage> {
    let request_id = name(raw.get("requestId"))?;
    let failed = HistoryMessage::HistoryFailed {
        request_id: request_id.clone(),
    };
    Some(match raw.get("type")?.as_str()? {
        "history_list" => HistoryMessage::HistoryList {
            sessions: array(raw.get("sessions"))?
                .iter()
                .take(MAX_SESSIONS)
                .filter_map(parse_session)
                .collect(),
            request_id,
            is_partial: is_true(raw.get("isPartial")),
        },
        "history_chunk" => HistoryMessage::HistoryChunk {
            items: array(raw.get("items"))?
                .iter()
                .take(MAX_CHUNK_ITEMS)
                .filter_map(parse_item)
                .collect(),
            request_id,
        },
        "history_end" => HistoryMessage::HistoryEnd {
            request_id,
            chunks: number(raw.get("chunks")).unwrap_or_default(),
            is_partial: is_true(raw.get("isPartial")),
        },
        // Never cut short like other text: half an image would still draw, as a broken one.
        "history_image_chunk" => match raw.get("data").and_then(Value::as_str) {
            Some(data) if super::values::utf16_len(data) <= MAX_IMAGE_CHUNK_UNITS => {
                HistoryMessage::HistoryImageChunk {
                    request_id,
                    data: data.to_owned(),
                }
            }
            _ => failed,
        },
        // Only image kinds drawn without running anything, which leaves out SVG.
        "history_image_end" => match name(raw.get("mediaType")) {
            Some(media_type) if IMAGE_TYPES.contains(&media_type.as_str()) => {
                HistoryMessage::HistoryImageEnd {
                    request_id,
                    chunks: number(raw.get("chunks")).unwrap_or_default(),
                    media_type,
                }
            }
            _ => failed,
        },
        "session_copied" => {
            let id = session_id(raw.get("id"));
            // Anything but a session id or a plain null is not to be resumed.
            if id.is_none() && raw.get("id").is_none_or(|id| !id.is_null()) {
                return Some(failed);
            }
            HistoryMessage::SessionCopied {
                request_id,
                id,
                prompt: long_text(raw.get("prompt")).unwrap_or_default(),
                images: images(raw.get("images")),
            }
        }
        "session_title" => match session_id(raw.get("id")) {
            Some(id) => HistoryMessage::SessionTitle {
                request_id,
                id,
                title: one_line_title(raw.get("title")),
                is_custom: is_true(raw.get("isCustom")),
            },
            None => failed,
        },
        "history_failed" => failed,
        _ => return None,
    })
}
